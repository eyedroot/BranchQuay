pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const DEFAULT_ADMIN_PORT: u16 = 47831;
pub mod client;
mod connections;
mod containers;
mod discover;
mod engine;
mod gateway;
pub mod import;
mod instances;
mod monitor;
mod node;
mod openapi;
mod otlp;
mod php_image;
mod routes;
mod runtime;
mod server;
mod site_address;
mod sockets;
mod tls;
mod traffic;
use anyhow::{bail, ensure, Context, Result};
pub use connections::CONNECTION_TARGETS;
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
pub use tls::{CertificateInfo, CA_NAME};
pub use traffic::DisplayedRequests;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Root {
    pub path: PathBuf,
    pub depth: usize,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub connections: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub local_https: bool,
    pub name: String,
    pub path: PathBuf,
    pub framework: String,
    pub branch: String,
    pub domain: String,
    pub runtime: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_image: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asset_build: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open_path: Option<String>,
    #[serde(skip)]
    pub runtime_options: Vec<String>,
    #[serde(skip)]
    definition: Option<String>,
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
    #[serde(skip)]
    pub repository_path: Option<PathBuf>,
    #[serde(skip)]
    pub checkout_path: Option<PathBuf>,
    #[serde(skip)]
    service_key: Option<String>,
    #[serde(skip)]
    route_candidates: Vec<String>,
}
fn is_false(value: &bool) -> bool {
    !value
}
impl Project {
    fn fingerprint(&self) -> String {
        let mut hash = Sha256::new();
        hash.update(serde_json::to_vec(self).unwrap());
        if let Some(definition) = &self.definition {
            hash.update(definition);
        }
        format!("{:x}", hash.finalize())
    }
    fn uses_engine(&self) -> bool {
        matches!(
            self.runtime.as_str(),
            "docker" | "docker-php" | "docker-php-mix" | "compose" | "supabase"
        )
    }
}
#[derive(Default, Serialize, Deserialize, Clone)]
#[serde(default)]
struct Config {
    roots: Vec<Root>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    worktree_routes: BTreeMap<String, String>,
    connections: BTreeMap<String, BTreeMap<String, String>>,
    local_https: BTreeMap<String, bool>,
    trusted: BTreeMap<String, String>,
    engine: Option<String>,
    primary_engine: Option<String>,
    runtimes: BTreeMap<String, String>,
    idle_minutes: Option<u64>,
    idle_overrides: BTreeMap<String, u64>,
}
struct State {
    changes: tokio::sync::watch::Sender<u64>,
    dir: PathBuf,
    config: Config,
    projects: Vec<Project>,
    manager: runtime::Manager,
    engine: engine::Catalog,
    starting: HashSet<String>,
    stopping: Option<String>,
    failures: HashMap<String, String>,
    failed_logs: HashMap<String, String>,
    launch_lock: std::sync::Arc<std::sync::Mutex<()>>,
    closing: std::sync::Arc<std::sync::atomic::AtomicBool>,
    services: std::sync::Arc<instances::Services>,
    hits: HashMap<String, u64>,
    used: HashMap<String, Instant>,
    traffic: traffic::Traffic,
    history_epoch: u64,
    traces: Option<otlp::Traces>,
    trace_revision: u64,
    tracking: Value,
    containers: Vec<sockets::Endpoint>,
    port: u16,
    admin_port: u16,
    tls: Option<tls::Certificates>,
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
    fn services_for(
        dir: &std::path::Path,
        config: &Config,
        engine: &engine::Engine,
    ) -> Result<std::sync::Arc<instances::Services>> {
        let key = engine.key();
        let folder = if config.primary_engine.as_ref().is_none_or(|k| k == &key) {
            dir.to_path_buf()
        } else {
            let folder = dir.join("engines").join(key);
            fs::create_dir_all(&folder)?;
            folder
        };
        Ok(std::sync::Arc::new(instances::Services::with_engine(
            folder,
            engine.clone(),
        )))
    }

    fn select_engine(&mut self, choice: Option<String>, catalog: engine::Catalog) -> Result<()> {
        ensure!(catalog.known(), "Unknown local Docker engine");
        let mut config = self.config.clone();
        config.engine = choice;
        if self.engine.current != catalog.current {
            ensure!(
                self.starting.is_empty()
                    && self.stopping.is_none()
                    && self.manager.scopes().is_empty()
                    && self.services.scopes().is_empty(),
                "Stop Docker projects and services before switching engines"
            );
            ensure!(
                std::sync::Arc::strong_count(&self.services) == 1,
                "Another service operation is in progress"
            );
            let services = Self::services_for(&self.dir, &config, &catalog.current)?;
            for project in self.projects.iter().filter(|p| p.uses_engine()) {
                config.trusted.remove(&project.id);
            }
            self.save(config)?;
            self.services = services;
            self.containers.clear();
            self.tracking = json!({"status":"starting","message":""});
        } else {
            self.save(config)?;
        }
        self.engine = catalog;
        Ok(())
    }

    fn authorization(&self, p: &Project) -> String {
        if p.uses_engine() {
            format!("{}-{}", p.fingerprint(), self.engine.current.key())
        } else {
            p.fingerprint()
        }
    }

    fn open(dir: PathBuf, port: u16, tls: Option<tls::Certificates>) -> Result<Self> {
        let file = dir.join("config.json");
        let config = if file.exists() {
            serde_json::from_slice(&fs::read(file)?)?
        } else {
            Config::default()
        };
        let engine = engine::Catalog::discover(config.engine.as_deref());
        let services = Self::services_for(&dir, &config, &engine.current)?;
        let (changes, _) = tokio::sync::watch::channel(0);
        let mut state = Self {
            changes: changes.clone(),
            services,
            engine,
            starting: Default::default(),
            stopping: None,
            failures: Default::default(),
            failed_logs: Default::default(),
            launch_lock: Default::default(),
            closing: Default::default(),
            dir,
            port,
            admin_port: 0,
            tls,
            config,
            projects: vec![],
            manager: Default::default(),
            hits: Default::default(),
            used: Default::default(),
            traffic: traffic::Traffic::new(changes),
            history_epoch: 0,
            traces: None,
            trace_revision: 0,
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
        let mut projects = discover::scan(&config.roots)?;
        config.runtimes.retain(|id, choice| {
            projects
                .iter()
                .any(|p| &p.id == id && p.runtime_options.contains(choice))
        });
        config
            .connections
            .retain(|id, _| projects.iter().any(|p| &p.id == id));
        config
            .local_https
            .retain(|id, _| projects.iter().any(|p| &p.id == id));
        for p in &mut projects {
            if let Some(choice) = config.runtimes.get(&p.id) {
                discover::choose(p, choice)?
            }
            p.configure_connections(&config);
            p.definition = discover::definition_digest(p);
        }
        routes::group_candidates(&mut projects);
        if config.primary_engine.is_none() && self.engine.known() {
            config.primary_engine = Some(self.engine.current.key());
        }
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
        config
            .worktree_routes
            .retain(|owner, _| ids.contains(owner));
        for old in &self.projects {
            if fingerprints.get(&old.id) != Some(&old.fingerprint()) {
                self.manager.stop(&old.id)?;
                self.failures.remove(&old.id);
                self.failed_logs.remove(&old.id);
                self.used.remove(&old.id);
                self.hits.remove(&old.id);
            }
        }
        config.trusted.retain(|id, digest| {
            projects
                .iter()
                .find(|p| &p.id == id)
                .is_some_and(|p| self.authorization(p) == *digest)
        });
        if let Some(tls) = &self.tls {
            if tls.needs_renewal()
                || !projects
                    .iter()
                    .map(|p| &p.domain)
                    .eq(self.projects.iter().map(|p| &p.domain))
            {
                tls.update(&projects)?;
            }
        }
        if config.roots != self.config.roots
            || config.worktree_routes != self.config.worktree_routes
            || config.trusted != self.config.trusted
            || config.connections != self.config.connections
            || config.local_https != self.config.local_https
            || config.runtimes != self.config.runtimes
            || config.primary_engine != self.config.primary_engine
        {
            self.save(config)?;
        }
        self.projects = projects;
        Ok(())
    }
    fn trusted(&self, p: &Project) -> bool {
        self.config.trusted.get(&p.id) == Some(&self.authorization(p))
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
    fn ready_port(&mut self, id: &str) -> Result<Option<u16>> {
        let plan = self.plan(id)?;
        for p in &plan {
            ensure!(
                self.stopping.as_ref() != Some(&p.id),
                "{} is stopping",
                p.name
            );
            ensure!(self.trusted(p), "Review and trust {} first", p.name);
        }
        let mut port = 0;
        for p in plan {
            port = match self.manager.port(&p.id) {
                Some(n) => n,
                None => return Ok(None),
            };
            self.used.insert(p.id, Instant::now());
        }
        Ok(Some(port))
    }
    fn busy(&mut self, id: &str) -> bool {
        if self.starting.contains(id) || self.stopping.as_deref() == Some(id) {
            return true;
        }
        for p in &self.projects {
            if p.id != id
                && (self.stopping.as_ref() == Some(&p.id) || self.manager.port(&p.id).is_some())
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
        let mut list = vec![];
        for p in &self.projects {
            let mut item = json!(p);
            if p.runtime_options.len() > 1 {
                item["runtime_options"] = json!(p.runtime_options);
                item["runtime_override"] = json!(self.config.runtimes.get(&p.id));
            }
            if p.uses_engine() {
                item["engine_name"] = json!(self.engine.current.name);
            }
            let running = self.manager.port(&p.id).is_some();
            item["starting"] = json!(!running && self.starting.contains(&p.id));
            item["stopping"] = json!(self.stopping.as_ref() == Some(&p.id));
            if let Some(err) = self.failures.get(&p.id) {
                item["startup_error"] = json!(err);
            }
            if let Some(group) = &p.worktree_group {
                item["worktree_group"] = json!(group);
                item["linked_roots"] = json!(p.linked_roots);
            }
            if let (Some(repository), Some(checkout)) = (&p.repository_path, &p.checkout_path) {
                item["repository_path"] = json!(repository);
                item["checkout_path"] = json!(checkout);
            }
            item["dependency_ids"] = json!(p.depends_on);
            self.describe_route(p, &mut item);
            item["depends_on"] = json!(p
                .depends_on
                .iter()
                .map(|id| self.project(id).map_or_else(|_| id.clone(), |d| d.name))
                .collect::<Vec<_>>());
            let effective = self.idle_effective(p);
            item["idle_override"] = json!(self.config.idle_overrides.get(&p.id));
            item["idle_effective"] = json!(effective);
            item["seconds_left"] = json!(if p.worker_of.is_none() && effective > 0 && running {
                self.used.get(&p.id).map(|t| {
                    effective
                        .saturating_mul(60)
                        .saturating_sub(t.elapsed().as_secs())
                })
            } else {
                None
            });
            item["trusted"] = json!(self.trusted(p));
            item["running"] = json!(running);
            let url = site_address::origin(&p.domain, self.port, self.tls.is_some());
            if let Some(path) = &p.open_path {
                item["open_url"] = Value::String(format!("{url}{path}"));
            }
            item["url"] = Value::String(url);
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
        let events = self.traffic.events();
        self.state_with_events(events)
    }
    fn state_with_events(&mut self, events: Value) -> Value {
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
        let mut state = json!({
            "containers":containers, "tracking":tracking, "roots":self.config.roots,
            "idle_minutes":self.config.idle_minutes, "history_epoch":self.history_epoch,
            "otlp":self.traces.is_some(), "trace_revision":self.trace_revision,
            "capture":self.traffic.capture(), "https":self.tls.is_some(),
        });
        state["projects"] = Value::Array(list);
        state["events"] = events;
        state
    }
    fn action(&mut self, action: &str, input: Value) -> Result<Value> {
        let id = input["id"].as_str().unwrap_or("");
        match action {
            "state" => return Ok(self.state()),
            "connection" => self.configure_connection(id, &input)?,
            "local-https" => {
                let p = self.project(id)?;
                ensure!(
                    p.worker_of.is_none()
                        && matches!(
                            p.runtime.as_str(),
                            "docker" | "docker-php" | "docker-php-mix"
                        ),
                    "Unsupported project runtime"
                );
                ensure!(
                    !self.starting.contains(id)
                        && self.stopping.as_deref() != Some(id)
                        && self.manager.port(id).is_none(),
                    "Stop this project first"
                );
                let enabled = input["enabled"]
                    .as_bool()
                    .context("Invalid HTTPS setting")?;
                if enabled {
                    ensure!(
                        self.tls.is_some() && p.port != 443 && p.port != self.port,
                        "HTTPS unavailable or port conflict"
                    );
                }
                let mut config = self.config.clone();
                if enabled {
                    config.local_https.insert(id.into(), true);
                } else {
                    config.local_https.remove(id);
                }
                if config.local_https != self.config.local_https {
                    config.trusted.remove(id);
                    self.refresh(config)?;
                }
            }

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
                self.history_epoch = self.history_epoch.wrapping_add(1);
                if let Some(traces) = &mut self.traces {
                    *traces = Default::default();
                }
                self.hits.clear();
            }
            "traffic" => {
                let mut detail = self
                    .traffic
                    .detail(input["trace_id"].as_u64().context("Invalid trace ID")?)
                    .context("Request expired")?;
                if let Some(traces) = &self.traces {
                    traces.attach(&mut detail);
                }
                return Ok(detail);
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
            "runtime" => {
                let p = self.project(id)?;
                ensure!(
                    p.runtime_options.len() > 1,
                    "Project has no alternative runtime"
                );
                ensure!(
                    !self.starting.contains(id)
                        && self.stopping.as_deref() != Some(id)
                        && self.manager.port(id).is_none(),
                    "Stop this project first"
                );
                let mut config = self.config.clone();
                match input.get("runtime") {
                    Some(Value::Null) => {
                        config.runtimes.remove(id);
                    }
                    Some(Value::String(choice)) if p.runtime_options.contains(choice) => {
                        config.runtimes.insert(id.into(), choice.clone());
                    }
                    _ => bail!("Unsupported runtime for this project"),
                }
                if config.runtimes != self.config.runtimes {
                    config.trusted.remove(id);
                    self.refresh(config)?;
                    self.failures.remove(id);
                }
            }
            "trust" => {
                let mut config = self.config.clone();
                let p = self.project(id)?;
                config.trusted.insert(id.into(), self.authorization(&p));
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
            "logs" => {
                self.project(id)?;
                let mut logs = self
                    .failed_logs
                    .get(id)
                    .cloned()
                    .unwrap_or_else(|| self.manager.logs(id));
                if let Some(message) = self.failures.get(id) {
                    logs = format!("{message}\n{logs}");
                }
                return Ok(json!({"logs":logs}));
            }
            _ => bail!("Unknown action"),
        }
        Ok(json!({}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn launch(state: State, id: &str) -> Result<State> {
        let shared = std::sync::Arc::new(std::sync::Mutex::new(state));
        server::start(&shared, id)?;
        Ok(std::sync::Arc::into_inner(shared)
            .unwrap()
            .into_inner()
            .unwrap())
    }
    #[test]
    fn clearing_history_invalidates_details_even_before_another_event() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut state = State::open(dir.path().into(), 47100, None)?;
        let previous = state.state()["history_epoch"].clone();
        state.action("clear", json!({}))?;
        assert_ne!(state.state()["history_epoch"], previous);
        Ok(())
    }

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
        assert!(state.ready_port(&worker.id).is_err());
        state.action("trust", json!({"id":worker.id}))?;
        state = launch(state, &worker.id)?;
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
        state = launch(state, &id)?;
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
        state = launch(state, &id)?;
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
        state = launch(state, "web")?;
        state = launch(state, "worker")?;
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
    fn a_failed_start_preserves_logs_without_repeated_notifications() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(
            dir.path().join("branchquay.toml"),
            "[services.short]\ncommand=['/bin/echo','finished']",
        )?;
        let mut state = State::open(dir.path().into(), 47100, None)?;
        state.action("add", json!({"path":dir.path(),"depth":0}))?;
        let id = state.projects[0].id.clone();
        state.action("trust", json!({"id":id}))?;
        let shared = std::sync::Arc::new(std::sync::Mutex::new(state));
        assert!(server::start(&shared, &id).is_err());
        let mut state = shared.lock().unwrap();
        assert!(state.failures.contains_key(&id));
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while state.manager.port(&id).is_some() {
            assert!(Instant::now() < deadline, "Process did not finish");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let mut updates = state.changes.subscribe();
        assert!(state.action("logs", json!({"id":&id}))?["logs"]
            .as_str()
            .unwrap()
            .contains("finished"));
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
        state = launch(state, &id)?;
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
