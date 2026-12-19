pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub mod client;
mod discover;
mod instances;
mod monitor;
mod runtime;
mod server;
mod sockets;
mod tls;
mod traffic;
use anyhow::{bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
pub use server::{serve, serve_desktop, serve_ready, Desktop};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::PathBuf,
    time::Instant,
};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Root {
    pub path: PathBuf,
    pub depth: usize,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    pub framework: String,
    pub branch: String,
    pub domain: String,
    pub runtime: String,
    pub command: Vec<String>,
    pub port: u16,
    pub cloud_ref: Option<String>,
    pub idle: u64,
    pub depends_on: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_of: Option<String>,
    // Checkout grouping is for display only. Adding a linked folder must not invalidate trust.
    #[serde(skip)]
    pub worktree_group: Option<String>,
    #[serde(skip)]
    pub linked_roots: Vec<PathBuf>,
}
impl Project {
    fn fingerprint(&self) -> String {
        format!("{:x}", Sha256::digest(serde_json::to_vec(self).unwrap()))
    }
}
#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default)]
struct Config {
    roots: Vec<Root>,
    trusted: BTreeMap<String, String>,
    idle_minutes: Option<u64>,
    idle_overrides: BTreeMap<String, u64>,
}
struct State {
    changes: tokio::sync::watch::Sender<u64>,
    dir: PathBuf,
    config: Config,
    projects: Vec<Project>,
    manager: runtime::Manager,
    services: std::sync::Arc<instances::Services>,
    hits: HashMap<String, u64>,
    used: HashMap<String, Instant>,
    traffic: traffic::Traffic,
    tracking: Value,
    containers: Vec<sockets::Endpoint>,
    port: u16,
    tls: Option<tls::Certificates>,
    tls_initialized: bool,
}
pub fn home() -> Result<PathBuf> {
    let path = std::env::var_os("BRANCHQUAY_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config/branchquay")
        });
    ensure!(path.is_absolute(), "Use an absolute configuration path");
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(&path)?;
    Ok(path)
}
impl State {
    fn open(dir: PathBuf, port: u16, tls: Option<tls::Certificates>) -> Result<Self> {
        let file = dir.join("config.json");
        let config = if file.exists() {
            serde_json::from_slice(&fs::read(file)?)?
        } else {
            Config::default()
        };
        let (changes, _) = tokio::sync::watch::channel(0);
        let mut state = Self {
            changes: changes.clone(),
            services: std::sync::Arc::new(instances::Services::new(dir.clone())),
            dir,
            port,
            tls,
            tls_initialized: false,
            config,
            projects: vec![],
            manager: Default::default(),
            hits: Default::default(),
            used: Default::default(),
            traffic: traffic::Traffic::new(changes),
            tracking: json!({"status":"starting","message":""}),
            containers: Vec::new(),
        };
        state.refresh(state.config.clone())?;
        Ok(state)
    }
    fn save(&mut self, config: Config) -> Result<()> {
        let f = tempfile::NamedTempFile::new_in(&self.dir)?;
        serde_json::to_writer_pretty(&f, &config)?;
        f.persist(self.dir.join("config.json"))?;
        self.config = config;
        Ok(())
    }
    fn refresh(&mut self, mut config: Config) -> Result<()> {
        let projects = discover::scan(&config.roots)?;
        let mut names = HashSet::new();
        let mut ids = HashSet::new();
        for p in &projects {
            ensure!(
                p.domain.ends_with(".localhost")
                    && p.domain.bytes().all(|b| b.is_ascii_lowercase()
                        || b.is_ascii_digit()
                        || b".-".contains(&b))
                    && names.insert(&p.domain),
                "Invalid or duplicate local domain: {}",
                p.domain
            );
            ensure!(ids.insert(&p.id), "Duplicate project identifier");
        }
        let fingerprints: HashMap<_, _> =
            projects.iter().map(|p| (&p.id, p.fingerprint())).collect();
        for old in &self.projects {
            if fingerprints.get(&old.id) != Some(&old.fingerprint()) {
                self.manager.stop(&old.id)?;
                self.used.remove(&old.id);
                self.hits.remove(&old.id);
            }
        }
        config
            .trusted
            .retain(|id, digest| fingerprints.get(id) == Some(digest));
        if let Some(tls) = &self.tls {
            if !self.tls_initialized
                || !projects
                    .iter()
                    .map(|p| &p.domain)
                    .eq(self.projects.iter().map(|p| &p.domain))
            {
                tls.update(&projects)?;
                self.tls_initialized = true;
            }
        }
        if config.roots != self.config.roots || config.trusted != self.config.trusted {
            self.save(config)?;
        }
        self.projects = projects;
        Ok(())
    }
    fn trusted(&self, p: &Project) -> bool {
        self.config.trusted.get(&p.id) == Some(&p.fingerprint())
    }
    fn project(&self, id: &str) -> Result<Project> {
        self.projects
            .iter()
            .find(|p| p.id == id)
            .cloned()
            .context("Unknown project")
    }
    fn order(&self, id: &str, stack: &mut HashSet<String>, out: &mut Vec<Project>) -> Result<()> {
        if out.iter().any(|p| p.id == id) {
            return Ok(());
        }
        ensure!(stack.insert(id.into()), "Dependency cycle");
        let p = self.project(id)?;
        for dependency in &p.depends_on {
            self.order(dependency, stack, out)?;
        }
        stack.remove(id);
        out.push(p);
        Ok(())
    }
    fn plan(&self, id: &str) -> Result<Vec<Project>> {
        let mut plan = vec![];
        self.order(id, &mut HashSet::new(), &mut plan)?;
        Ok(plan)
    }
    fn start(&mut self, id: &str) -> Result<u16> {
        let plan = self.plan(id)?;
        for p in &plan {
            ensure!(self.trusted(p), "Review and trust {} first", p.name);
        }
        let mut port = 0;
        for p in plan {
            port = match self.manager.port(&p.id) {
                Some(n) => n,
                None => self.manager.start(&p)?,
            };
            self.used.insert(p.id, Instant::now());
        }
        Ok(port)
    }
    fn busy(&mut self, id: &str) -> bool {
        for p in &self.projects {
            if p.id != id
                && self.manager.port(&p.id).is_some()
                && self.plan(&p.id).is_ok_and(|v| v.iter().any(|q| q.id == id))
            {
                return true;
            }
        }
        false
    }
    fn idle_effective(&self, p: &Project) -> u64 {
        self.config
            .idle_overrides
            .get(&p.id)
            .copied()
            .or(self.config.idle_minutes)
            .unwrap_or(p.idle)
    }
    fn idle(&mut self) {
        let running = self.used.len();
        self.used.retain(|id, _| self.manager.port(id).is_some());
        if self.used.len() != running {
            self.changes.send_modify(|n| *n = n.wrapping_add(1));
        }
        for p in self.projects.clone() {
            let minutes = self.idle_effective(&p);
            if p.worker_of.is_none()
                && minutes > 0
                && self
                    .used
                    .get(&p.id)
                    .is_some_and(|t| t.elapsed().as_secs() / 60 >= minutes)
                && !self.busy(&p.id)
                && self.manager.stop(&p.id).is_ok()
            {
                self.used.remove(&p.id);
            }
        }
    }
    fn scopes(&self) -> monitor::Scopes {
        let mut scopes = self.manager.scopes();
        scopes.extend(self.services.scopes());
        scopes.sort_unstable();
        scopes
    }
    fn project_list(&mut self, counts: bool) -> Vec<Value> {
        let scheme = if self.tls.is_some() { "https" } else { "http" };
        let mut list = vec![];
        for p in &self.projects {
            let mut item = json!(p);
            if let Some(group) = &p.worktree_group {
                item["worktree_group"] = json!(group);
                item["linked_roots"] = json!(p.linked_roots);
            }
            item["dependency_ids"] = json!(p.depends_on);
            item["depends_on"] = json!(p
                .depends_on
                .iter()
                .map(|id| self.project(id).map_or_else(|_| id.clone(), |d| d.name))
                .collect::<Vec<_>>());
            let effective = self.idle_effective(p);
            item["idle_override"] = json!(self.config.idle_overrides.get(&p.id));
            item["idle_effective"] = json!(effective);
            item["seconds_left"] = json!(if p.worker_of.is_none()
                && effective > 0
                && self.manager.port(&p.id).is_some()
            {
                self.used.get(&p.id).map(|t| {
                    effective
                        .saturating_mul(60)
                        .saturating_sub(t.elapsed().as_secs())
                })
            } else {
                None
            });
            item["trusted"] = json!(self.trusted(p));
            item["running"] = json!(self.manager.port(&p.id).is_some());
            item["url"] = json!(format!("{scheme}://{}:{}", p.domain, self.port));
            if counts {
                item["requests"] = json!(self.hits.get(&p.id).copied().unwrap_or(0));
            }
            if p.worker_of.is_some() {
                item["url"] = Value::Null;
                item["domain"] = Value::Null;
            }
            if p.runtime == "external" && p.port == 0 {
                item["url"] = Value::Null;
            }
            if let Some(reference) = &p.cloud_ref {
                item["url"] = json!(format!(
                    "https://supabase.com/dashboard/project/{reference}"
                ));
                item["domain"] = json!(format!("{reference}.supabase.co"));
            }
            list.push(item);
        }
        list
    }
    fn state(&mut self) -> Value {
        let list = self.project_list(true);
        let scopes = self.scopes();
        let tracked = !scopes.is_empty();
        let containers: Vec<_> = self
            .containers
            .iter()
            .filter(|c| scopes.iter().any(|s| s.0 == c.project))
            .collect();
        let tracking = if tracked {
            self.tracking.clone()
        } else {
            json!({"status":"idle","message":""})
        };
        json!({"containers":containers,"tracking":tracking,"roots":self.config.roots,"idle_minutes":self.config.idle_minutes,"projects":list,"events":self.traffic.events(),"capture":self.traffic.capture(),"https":self.tls.is_some()})
    }
    fn action(&mut self, action: &str, input: Value) -> Result<Value> {
        let id = input["id"].as_str().unwrap_or("");
        match action {
            "state" => return Ok(self.state()),
            "idle" => {
                let value = input.get("minutes").context("Missing idle minutes")?;
                let minutes = if value.is_null() {
                    None
                } else {
                    let n = value.as_u64().context("Invalid idle minutes")?;
                    ensure!(n <= 10080, "Invalid idle minutes");
                    Some(n)
                };
                let mut config = self.config.clone();
                if let Some(id_value) = input.get("id") {
                    let id = id_value.as_str().context("Invalid project ID")?;
                    self.project(id)?;
                    if let Some(n) = minutes {
                        config.idle_overrides.insert(id.into(), n);
                    } else {
                        config.idle_overrides.remove(id);
                    }
                } else {
                    config.idle_minutes = minutes;
                }
                self.save(config)?;
            }
            "capture" => self.traffic.set_capture(
                input["enabled"]
                    .as_bool()
                    .context("Missing capture preference")?,
            ),
            "clear" => {
                self.traffic.clear();
                self.hits.clear();
            }
            "traffic" => {
                return self
                    .traffic
                    .detail(input["trace_id"].as_u64().context("Invalid trace ID")?)
                    .context("Request expired")
            }

            "add" | "remove" | "scan" => {
                let mut config = self.config.clone();
                if action != "scan" {
                    let path = input["path"].as_str().context("Missing path")?;
                    let path = if let Some(tail) = path.strip_prefix("~/") {
                        PathBuf::from(std::env::var_os("HOME").context("HOME")?).join(tail)
                    } else {
                        PathBuf::from(path)
                    };
                    ensure!(path.is_absolute(), "Choose an absolute path");
                    if action == "add" {
                        let path = path.canonicalize()?;
                        ensure!(
                            path.is_dir() && path.parent().is_some(),
                            "Choose a project folder"
                        );
                        let depth = input["depth"].as_u64().unwrap_or(2) as usize;
                        ensure!(depth <= 8, "Maximum depth is 8");
                        config.roots.retain(|r| r.path != path);
                        config.roots.push(Root { path, depth });
                    } else {
                        let path = path.canonicalize().unwrap_or(path);
                        config.roots.retain(|r| r.path != path);
                    }
                }
                self.refresh(config)?;
                if action == "remove" {
                    let mut config = self.config.clone();
                    config
                        .idle_overrides
                        .retain(|id, _| self.projects.iter().any(|p| &p.id == id));
                    if config.idle_overrides != self.config.idle_overrides {
                        self.save(config)?;
                    }
                }
            }
            "trust" => {
                let mut config = self.config.clone();
                let p = self.project(id)?;
                config.trusted.insert(id.into(), p.fingerprint());
                self.save(config)?;
            }
            "revoke" | "stop" => {
                self.project(id)?;
                ensure!(!self.busy(id), "Stop dependent services first");
                self.manager.stop(id)?;
                self.used.remove(id);
                if action == "revoke" {
                    let mut config = self.config.clone();
                    config.trusted.remove(id);
                    self.save(config)?;
                }
            }
            "start" => return Ok(json!({"port":self.start(id)?})),
            "logs" => {
                self.project(id)?;
                return Ok(json!({"logs":self.manager.logs(id)}));
            }
            _ => bail!("Unknown action"),
        }
        Ok(json!({}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn worker_explicit_start_and_stop() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(dir.path().join("branchquay.toml"), "[services.api]\nruntime='external'\nport=8000\n[services.jobs]\nworker_of='api'\ncommand=['/bin/sleep','60']")?;
        let mut state = State::open(dir.path().into(), 47100, None)?;
        state.action("add", json!({"path":dir.path(),"depth":0}))?;
        let worker = state
            .projects
            .iter()
            .find(|p| p.name == "jobs")
            .unwrap()
            .clone();
        assert!(state.action("start", json!({"id":worker.id})).is_err());
        state.action("trust", json!({"id":worker.id}))?;
        state.action("start", json!({"id":worker.id}))?;
        state.used.insert(
            worker.id.clone(),
            Instant::now() - std::time::Duration::from_secs(100000),
        );
        state.idle();
        assert!(state.manager.port(&worker.id).is_some());
        let item = state.state()["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == worker.id)
            .unwrap()
            .clone();
        assert!(item["url"].is_null());
        assert!(item["domain"].is_null());
        assert!(state.action("logs", json!({"id":worker.id})).is_ok());
        state.action("stop", json!({"id":worker.id}))?;
        assert!(state.manager.port(&worker.id).is_none());
        Ok(())
    }
    #[test]
    fn idle_settings_persist_and_control_expiration() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(
            dir.path().join("branchquay.toml"),
            "[services.web]\nruntime='external'\nport=8000\nidle=5",
        )?;
        let mut state = State::open(dir.path().into(), 47100, None)?;
        state.action("add", json!({"path":dir.path(),"depth":0}))?;
        let id = state.projects[0].id.clone();
        let original_idle = state.projects[0].idle;
        state.action("idle", json!({"minutes":2}))?;
        state.action("idle", json!({"id":id,"minutes":0}))?;
        assert!(!state.trusted(&state.projects[0]));
        state.action("trust", json!({"id":id}))?;
        state.start(&id)?;
        state.used.insert(
            id.clone(),
            Instant::now() - std::time::Duration::from_secs(180),
        );
        state.idle();
        assert!(state.manager.port(&id).is_some());
        assert_eq!(state.state()["projects"][0]["seconds_left"], Value::Null);
        state.action("idle", json!({"id":id,"minutes":null}))?;
        state.idle();
        assert!(state.manager.port(&id).is_none());
        drop(state);
        let mut state = State::open(dir.path().into(), 47100, None)?;
        assert_eq!(state.state()["idle_minutes"], 2);
        assert_eq!(state.state()["projects"][0]["idle_effective"], 2);
        assert!(state
            .action("idle", json!({"id":"missing","minutes":1}))
            .is_err());
        assert!(state.action("idle", json!({"minutes":10081})).is_err());
        state.action("idle", json!({"minutes":null}))?;
        assert_eq!(
            state.state()["projects"][0]["idle_effective"],
            original_idle
        );
        Ok(())
    }
    #[test]
    fn an_extreme_idle_value_cannot_wrap_the_remaining_time() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(
            dir.path().join("branchquay.toml"),
            "[idle]\nminutes=9223372036854775807\n[services.web]\nruntime='external'\nport=8000",
        )?;
        let mut state = State::open(dir.path().into(), 47100, None)?;
        state.action("add", json!({"path":dir.path(),"depth":0}))?;
        let id = state.projects[0].id.clone();
        state.action("trust", json!({"id":id}))?;
        state.start(&id)?;
        assert!(
            state.state()["projects"][0]["seconds_left"]
                .as_u64()
                .unwrap()
                > i64::MAX as u64
        );
        Ok(())
    }

    #[test]
    fn idle_preserves_a_shared_dependency_until_the_last_user_stops() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut state = State::open(dir.path().into(), 47100, None)?;
        for name in ["store", "web", "worker"] {
            let mut project = Project {
                id: name.into(),
                name: name.into(),
                runtime: "external".into(),
                idle: 1,
                ..Project::default()
            };
            if name != "store" {
                project.depends_on.push("store".into());
            }
            state
                .config
                .trusted
                .insert(name.into(), project.fingerprint());
            state.projects.push(project);
        }
        state.start("web")?;
        state.start("worker")?;
        let expired = Instant::now() - std::time::Duration::from_secs(61);
        for id in ["web", "store"] {
            state.used.insert(id.into(), expired);
        }
        state.idle();
        assert_eq!(state.manager.port("web"), None);
        assert!(state.manager.port("store").is_some());
        assert!(state.action("stop", json!({"id":"store"})).is_err());
        state.action("stop", json!({"id":"worker"}))?;
        state.idle();
        assert_eq!(state.manager.port("store"), None);
        Ok(())
    }
    #[test]
    fn an_exited_process_notifies_the_window_once_and_keeps_its_log() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(
            dir.path().join("branchquay.toml"),
            "[services.short]\ncommand=['/bin/echo','finished']",
        )?;
        let mut state = State::open(dir.path().into(), 47100, None)?;
        state.action("add", json!({"path":dir.path(),"depth":0}))?;
        let id = state.projects[0].id.clone();
        state.action("trust", json!({"id":id}))?;
        state.start(&id)?;
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while state.manager.port(&id).is_some() {
            assert!(Instant::now() < deadline, "Process did not finish");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let mut updates = state.changes.subscribe();
        state.idle();
        assert!(updates.has_changed()?);
        assert!(state.manager.logs(&id).contains("finished"));
        updates.borrow_and_update();
        state.idle();
        assert!(!updates.has_changed()?);
        Ok(())
    }

    #[test]
    fn refresh_preserves_unchanged_trust_and_revokes_changed_service() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("branchquay.toml");
        fs::write(&file, "[services.web]\nruntime='external'\nport=8000")?;
        let mut state = State::open(dir.path().into(), 47100, None)?;
        state.action("add", json!({"path":dir.path(),"depth":0}))?;
        let id = state.projects[0].id.clone();
        state.action("trust", json!({"id":id}))?;
        state.action("start", json!({"id":id}))?;
        state.refresh(state.config.clone())?;
        assert!(state.trusted(&state.projects[0]));
        assert_eq!(state.manager.port(&id), Some(8000));
        fs::write(&file, "[services.web]\nruntime='external'\nport=8001")?;
        state.refresh(state.config.clone())?;
        assert!(!state.trusted(&state.projects[0]));
        assert_eq!(state.manager.port(&id), None);
        Ok(())
    }
    #[test]
    fn external_supabase_only_links_to_dashboard() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(
            dir.path().join("branchquay.toml"),
            "[services.data]\nruntime='external'\nproject_ref='example123'",
        )?;
        let mut state = State::open(dir.path().into(), 47100, None)?;
        state.action("add", json!({"path":dir.path(),"depth":0}))?;
        let item = &state.state()["projects"][0];
        assert_eq!(
            item["url"],
            "https://supabase.com/dashboard/project/example123"
        );
        assert_eq!(item["running"], false);
        Ok(())
    }
}
