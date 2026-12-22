use crate::monitor::Scopes;
use anyhow::{anyhow, bail, ensure, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::Read,
    net::TcpListener,
    path::PathBuf,
    process::{Command, Stdio},
    sync::Mutex,
};

#[derive(Serialize)]
struct Preset {
    kind: &'static str,
    title: &'static str,
    category: &'static str,
    image: &'static str,
    versions: &'static [&'static str],
    port: u16,
    web_port: Option<u16>,
    username: Option<&'static str>,
    database: Option<&'static str>,
    auth: bool,
    persistent: bool,
    #[serde(skip)]
    mount: Option<&'static str>,
}
fn catalog() -> Vec<Preset> {
    let mut entries = Vec::new();
    let mut add = |kind,
                   title,
                   category,
                   image,
                   versions,
                   port,
                   web_port,
                   username: Option<&'static str>,
                   database,
                   mount: Option<&'static str>| {
        entries.push(Preset {
            kind,
            title,
            category,
            image,
            versions,
            port,
            web_port,
            username,
            database,
            auth: username.is_some(),
            persistent: mount.is_some(),
            mount,
        });
    };
    add(
        "postgres",
        "PostgreSQL",
        "database",
        "postgres",
        &["17", "18", "16"],
        5432,
        None,
        Some("postgres"),
        Some("postgres"),
        Some("/var/lib/postgresql/data"),
    );
    add(
        "redis",
        "Redis",
        "cache",
        "redis",
        &["7-alpine", "8-alpine"],
        6379,
        None,
        Some("default"),
        None,
        Some("/data"),
    );
    add(
        "mysql",
        "MySQL",
        "database",
        "mysql",
        &["8.4", "8.0"],
        3306,
        None,
        Some("root"),
        Some("app"),
        Some("/var/lib/mysql"),
    );
    add(
        "mariadb",
        "MariaDB",
        "database",
        "mariadb",
        &["11.4", "10.11"],
        3306,
        None,
        Some("root"),
        Some("app"),
        Some("/var/lib/mysql"),
    );
    add(
        "mongo",
        "MongoDB",
        "database",
        "mongo",
        &["8.0", "7"],
        27017,
        None,
        Some("admin"),
        Some("admin"),
        Some("/data/db"),
    );
    add(
        "valkey",
        "Valkey",
        "cache",
        "valkey/valkey",
        &["8-alpine"],
        6379,
        None,
        Some("default"),
        None,
        Some("/data"),
    );
    add(
        "memcached",
        "Memcached",
        "cache",
        "memcached",
        &["1.6-alpine"],
        11211,
        None,
        None,
        None,
        None,
    );
    add(
        "rabbitmq",
        "RabbitMQ",
        "queue",
        "rabbitmq",
        &["4-management"],
        5672,
        Some(15672),
        Some("local"),
        None,
        Some("/var/lib/rabbitmq"),
    );
    add(
        "mailpit",
        "Mailpit",
        "mail",
        "axllent/mailpit",
        &["latest"],
        1025,
        Some(8025),
        None,
        None,
        Some("/data"),
    );
    add(
        "clickhouse",
        "ClickHouse",
        "database",
        "clickhouse/clickhouse-server",
        &["25.8", "24.8"],
        8123,
        None,
        Some("local"),
        Some("app"),
        Some("/var/lib/clickhouse"),
    );
    entries
}
#[derive(Serialize, Deserialize)]
struct Instance {
    id: String,
    name: String,
    kind: String,
    version: String,
    port: u16,
    web_port: Option<u16>,
    password: Option<String>,
    archived: bool,
}
#[derive(Deserialize)]
struct Create {
    name: String,
    kind: String,
    version: String,
    #[serde(default)]
    port: u16,
    #[serde(default)]
    web_port: u16,
}
fn preset(kind: &str, version: &str) -> Result<Preset> {
    catalog()
        .into_iter()
        .find(|p| p.kind == kind && p.versions.contains(&version))
        .context("Unsupported service or image tag")
}
fn random() -> Result<String> {
    let mut bytes = [0u8; 20];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
fn docker(engine: &crate::engine::Engine) -> Command {
    let mut command = engine.command();
    command.stdin(Stdio::null()).stderr(Stdio::null());
    command
}
fn run(cmd: &mut Command, problem: &str) -> Result<String> {
    let out = cmd.output().context("Docker CLI unavailable")?;
    ensure!(out.status.success(), "{problem}");
    Ok(String::from_utf8(out.stdout)?.trim().to_owned())
}
struct Container {
    cid: String,
    status: String,
}
fn inventory(engine: &crate::engine::Engine) -> Result<HashMap<String, Container>> {
    let lines = run(
        docker(engine).args([
            "ps",
            "-a",
            "--no-trunc",
            "--filter",
            "label=io.branchquay.instance",
            "--format",
            r#"{{.ID}} {{.Names}} {{.State}} {{.Label "io.branchquay.instance"}}"#,
        ]),
        "Docker is not available",
    )?;
    let mut entries = HashMap::new();
    for line in lines.lines() {
        let fields: Vec<_> = line.split_whitespace().collect();
        if let [cid, name, status, id] = fields.as_slice() {
            if *name == format!("branchquay-svc-{id}") {
                let status = match *status {
                    "running" => "running",
                    "restarting" => "starting",
                    "exited" | "created" => "stopped",
                    _ => "unknown",
                };
                entries.insert(
                    id.to_string(),
                    Container {
                        cid: cid.to_string(),
                        status: status.into(),
                    },
                );
            }
        }
    }
    Ok(entries)
}
fn log_container<'a>(
    items: &[Instance],
    containers: &'a HashMap<String, Container>,
    id: &str,
) -> Result<&'a Container> {
    items
        .iter()
        .find(|item| item.id == id && !item.archived)
        .context("Unknown instance")?;
    let container = containers.get(id).context("Managed container not found")?;
    ensure!(
        container.cid.len() == 64 && container.cid.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid container ID"
    );
    Ok(container)
}

fn available(port: u16, records: &[Instance]) -> Result<TcpListener> {
    for _ in 0..16 {
        let guard = TcpListener::bind(("127.0.0.1", port)).context("Port already in use")?;
        let bound = guard.local_addr()?.port();
        if !records
            .iter()
            .any(|r| !r.archived && (r.port == bound || r.web_port == Some(bound)))
        {
            return Ok(guard);
        }
        if port != 0 {
            break;
        }
    }
    bail!("Port is reserved by another service")
}
impl Instance {
    fn volume(&self) -> String {
        format!("branchquay-data-{}", self.id)
    }
    fn network(&self) -> String {
        format!("branchquay-net-{}", self.id)
    }
    fn name(&self) -> String {
        format!("branchquay-svc-{}", self.id)
    }
    fn label(&self) -> String {
        format!("io.branchquay.instance={}", self.id)
    }
    fn info(&self, containers: Option<&HashMap<String, Container>>) -> Result<Value> {
        let spec = preset(&self.kind, &self.version)?;
        let status = if self.archived {
            "archived"
        } else if let Some(list) = containers {
            list.get(&self.id).map_or("missing", |c| c.status.as_str())
        } else {
            "unknown"
        };
        Ok(
            json!({"id":self.id,"kind":self.kind,"name":self.name,"version":self.version,"port":self.port,"web_port":self.web_port,"status":status,"volume":spec.persistent.then(||self.volume()),"username":spec.username,"database":spec.database,"network":self.network(),"internal_port":spec.port,"auth":spec.auth,"error":null}),
        )
    }
    fn prepare(
        &self,
        engine: &crate::engine::Engine,
        object: &str,
        name: &str,
        create: bool,
    ) -> Result<()> {
        let matching = run(
            docker(engine).args([
                object,
                "ls",
                "--filter",
                &format!("name=^{name}$"),
                "--filter",
                &format!("label={}", self.label()),
                "--format",
                "{{.Name}}",
            ]),
            "Docker storage inspection failed",
        )?;
        if matching.lines().any(|line| line == name) {
            return Ok(());
        }
        ensure!(
            create,
            "Original volume not found. Check the Docker context."
        );
        ensure!(
            !docker(engine)
                .args([object, "inspect", name])
                .stdout(Stdio::null())
                .status()?
                .success(),
            "Resource already exists without expected ownership"
        );
        run(
            docker(engine).args([object, "create", "--label", &self.label(), name]),
            "Cannot create private Docker resource",
        )?;
        Ok(())
    }
    fn ensure_image(&self, engine: &crate::engine::Engine) -> Result<String> {
        let p = preset(&self.kind, &self.version)?;
        let image = format!("{}:{}", p.image, self.version);
        if !docker(engine)
            .args(["image", "inspect", &image])
            .stdout(Stdio::null())
            .status()?
            .success()
        {
            run(
                docker(engine).args(["pull", &image]),
                "Image download failed. Check the Docker registry, platform and tag.",
            )?;
        }
        Ok(image)
    }
    fn provision(
        &self,
        engine: &crate::engine::Engine,
        image: &str,
        fresh: bool,
    ) -> Result<String> {
        let p = preset(&self.kind, &self.version)?;
        let mut cmd = docker(engine);
        cmd.args([
            "create",
            "--pull=never",
            "--name",
            &self.name(),
            "--hostname",
            &self.name(),
            "--label",
            &self.label(),
            "--network",
            &self.network(),
            "--network-alias",
            &self.name,
            "-p",
            &format!("127.0.0.1:{}:{}", self.port, p.port),
        ]);
        if let (Some(local), Some(remote)) = (self.web_port, p.web_port) {
            cmd.args(["-p", &format!("127.0.0.1:{local}:{remote}")]);
        }
        if let Some(mut mount) = p.mount {
            if self.kind == "postgres" && self.version == "18" {
                mount = "/var/lib/postgresql";
            }
            self.prepare(engine, "volume", &self.volume(), fresh)?;
            cmd.args([
                "--mount",
                &format!("type=volume,src={},dst={mount}", self.volume()),
            ]);
        }
        if p.kind == "mongo" {
            cmd.args(["--tmpfs", "/data/configdb"]);
        }
        self.prepare(engine, "network", &self.network(), true)?;
        let mut env = Vec::new();
        let password = self.password.as_deref().unwrap_or_default();
        match p.kind {
            "postgres" => env.push(("POSTGRES_PASSWORD", password)),
            "mysql" => env.extend([
                ("MYSQL_ROOT_PASSWORD", password),
                ("MYSQL_ROOT_HOST", "%"),
                ("MYSQL_DATABASE", "app"),
            ]),
            "mariadb" => env.extend([
                ("MARIADB_ROOT_PASSWORD", password),
                ("MARIADB_DATABASE", "app"),
            ]),
            "mongo" => env.extend([
                ("MONGO_INITDB_ROOT_USERNAME", "admin"),
                ("MONGO_INITDB_ROOT_PASSWORD", password),
            ]),
            "rabbitmq" => env.extend([
                ("RABBITMQ_DEFAULT_USER", "local"),
                ("RABBITMQ_DEFAULT_PASS", password),
            ]),
            "clickhouse" => {
                cmd.args(["--ulimit", "nofile=262144:262144"]);
                env.extend([
                    ("CLICKHOUSE_USER", "local"),
                    ("CLICKHOUSE_PASSWORD", password),
                    ("CLICKHOUSE_DB", "app"),
                ]);
            }
            "redis" | "valkey" => {
                cmd.args(["--user", p.kind, "--entrypoint", "/bin/sh"]);
                env.push(("BQ_PASSWORD", password));
            }
            "mailpit" => env.push(("MP_DATABASE", "/data/mailpit.db")),
            _ => {}
        }
        for (key, value) in env {
            cmd.env(key, value).args(["--env", key]);
        }
        cmd.arg(image);
        if matches!(p.kind, "redis" | "valkey") {
            cmd.args(["-c",&format!(r#"umask 077; printf 'requirepass %s\nappendonly yes\n' "$BQ_PASSWORD" > /tmp/local.conf && unset BQ_PASSWORD && exec {}-server /tmp/local.conf"#,p.kind)]);
        }
        run(
            &mut cmd,
            "Service creation failed. Check Docker storage and image compatibility.",
        )
    }
}

#[derive(Default)]
struct ActiveServices {
    scopes: Scopes,
    changed: bool,
}

pub struct Services {
    dir: PathBuf,
    engine: crate::engine::Engine,
    running: Mutex<ActiveServices>,
}
impl Services {
    #[cfg(test)]
    pub fn new(dir: PathBuf) -> Self {
        Self::with_engine(dir, crate::engine::Engine::default())
    }
    pub fn with_engine(dir: PathBuf, engine: crate::engine::Engine) -> Self {
        Self {
            dir,
            engine,
            running: Default::default(),
        }
    }
    pub fn scopes(&self) -> Scopes {
        self.running.lock().unwrap().scopes.clone()
    }
    pub fn take_scope_change(&self) -> bool {
        std::mem::take(&mut self.running.lock().unwrap().changed)
    }
    pub(crate) fn connection_port(&self, id: &str, key: &str) -> Result<u16> {
        let items = self.load()?;
        let instance = items
            .iter()
            .find(|item| item.id == id && !item.archived)
            .context("Unknown service")?;
        let matches = crate::CONNECTION_TARGETS
            .iter()
            .any(|(field, kinds)| *field == key && kinds.contains(&instance.kind.as_str()));
        ensure!(matches, "Service type does not match connection");
        Ok(instance.port)
    }
    fn store(&self, items: &[Instance]) -> Result<()> {
        let f = tempfile::NamedTempFile::new_in(&self.dir)?;
        serde_json::to_writer_pretty(&f, items)?;
        f.as_file().sync_all()?;
        f.persist(self.dir.join("instances.json"))?;
        Ok(())
    }
    fn load(&self) -> Result<Vec<Instance>> {
        let file = self.dir.join("instances.json");
        if !file.exists() {
            return Ok(vec![]);
        }
        let list: Vec<Instance> = serde_json::from_slice(&fs::read(file)?)
            .map_err(|_| anyhow!("Cannot read service registry"))?;
        for item in &list {
            ensure!(
                item.id.len() == 40 && item.id.bytes().all(|b| b.is_ascii_hexdigit()),
                "Invalid service ID"
            );
            preset(&item.kind, &item.version)?;
        }
        Ok(list)
    }
    fn update(&self, items: &[Instance], containers: &HashMap<String, Container>) {
        let scopes = items
            .iter()
            .filter(|i| !i.archived && containers.get(&i.id).is_some_and(|c| c.status == "running"))
            .map(|i| (i.name.clone(), "instance".to_owned(), i.id.clone()))
            .collect();
        let mut active = self.running.lock().unwrap();
        if active.scopes != scopes {
            active.scopes = scopes;
            active.changed = true;
        }
    }
    pub fn reopen(&self) {
        if let Ok(items) = self.load() {
            if !items.is_empty() {
                if let Ok(containers) = inventory(&self.engine) {
                    self.update(&items, &containers)
                }
            }
        }
    }
    pub fn handle(&self, op: &str, input: Value) -> Result<Value> {
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.dir.join("instances.lock"))?;
        if matches!(op, "list" | "credentials" | "logs") {
            lock.try_lock_shared()
        } else {
            lock.try_lock()
        }
        .context("Another service operation is in progress")?;
        let mut items = self.load()?;
        let id = input["id"].as_str().unwrap_or_default();
        if op == "credentials" {
            let record = items
                .iter()
                .find(|i| i.id == id && !i.archived)
                .context("Unknown instance")?;
            let p = preset(&record.kind, &record.version)?;
            return Ok(
                json!({"username":p.username,"database":p.database,"password":record.password}),
            );
        }
        if op == "logs" {
            items
                .iter()
                .find(|item| item.id == id && !item.archived)
                .context("Unknown instance")?;
        }
        let containers = inventory(&self.engine);
        if op == "list" {
            let mut active = vec![];
            let mut archived = vec![];
            if let Ok(list) = &containers {
                self.update(&items, list);
            }
            for item in &items {
                let info = item.info(containers.as_ref().ok())?;
                if item.archived {
                    archived.push(info)
                } else {
                    active.push(info)
                }
            }
            return Ok(
                json!({"catalog":catalog(),"docker":containers.is_ok(),"instances":active,"archived":archived}),
            );
        }
        let containers = containers?;
        if op == "logs" {
            let container = log_container(&items, &containers, id)?;
            let item = items
                .iter()
                .find(|item| item.id == id)
                .context("Unknown instance")?;
            let mut command = docker(&self.engine);
            command.args(["logs", "--tail", "200", &container.cid]);
            let logs = crate::runtime::container_log(command, item.password.as_deref())?;
            return Ok(json!({"logs": logs}));
        }
        if op == "create" {
            let req: Create =
                serde_json::from_value(input.clone()).context("Invalid instance settings")?;
            ensure!(
                req.name.len() <= 48
                    && req
                        .name
                        .as_bytes()
                        .first()
                        .is_some_and(u8::is_ascii_alphanumeric)
                    && req
                        .name
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b)),
                "Invalid instance name"
            );
            ensure!(
                !items.iter().any(|i| i.name.eq_ignore_ascii_case(&req.name)),
                "Name in use. Check archived services too."
            );
            let p = preset(&req.kind, &req.version)?;
            let port = available(req.port, &items)?;
            ensure!(
                req.web_port == 0 || p.web_port.is_some(),
                "This service does not have a separate web UI"
            );
            let web = p
                .web_port
                .map(|_| available(req.web_port, &items))
                .transpose()?;
            let item = Instance {
                id: random()?,
                name: req.name,
                kind: req.kind,
                version: req.version,
                port: port.local_addr()?.port(),
                web_port: web.as_ref().map(|g| g.local_addr().unwrap().port()),
                password: if p.auth { Some(random()?) } else { None },
                archived: false,
            };
            let image = item.ensure_image(&self.engine)?;
            drop((port, web));
            items.push(item);
            self.store(&items)?;
            let item = items.last().unwrap();
            let cid = match item.provision(&self.engine, &image, true) {
                Ok(cid) => cid,
                Err(err) => {
                    if !docker(&self.engine)
                        .args(["volume", "inspect", &item.volume()])
                        .stdout(Stdio::null())
                        .status()?
                        .success()
                    {
                        items.pop();
                        self.store(&items)?;
                    }
                    return Err(err);
                }
            };
            run(
                docker(&self.engine).args(["start", &cid]),
                "Cannot start service. Check the port and Docker runtime.",
            )?;
        } else {
            let index = items
                .iter()
                .position(|i| i.id == id)
                .context("Unknown instance")?;
            let item = &items[index];
            let container = containers.get(id);
            match op {
                "start" | "restore" => {
                    ensure!(item.archived == (op == "restore"), "Invalid service state");
                    if container.is_none_or(|c| c.status != "running") {
                        let cid = match container {
                            Some(c) => c.cid.clone(),
                            None => item.provision(
                                &self.engine,
                                &item.ensure_image(&self.engine)?,
                                false,
                            )?,
                        };
                        run(
                            docker(&self.engine).args(["start", &cid]),
                            "Cannot start service. Check its reserved ports.",
                        )?;
                    }
                    items[index].archived = false;
                }
                "stop" | "remove" => {
                    ensure!(!item.archived, "Already archived");
                    if let Some(c) = container {
                        if c.status == "running" || c.status == "starting" {
                            run(
                                docker(&self.engine).args(["stop", &c.cid]),
                                "Failed to stop service",
                            )?;
                        }
                        if op == "remove" {
                            run(
                                docker(&self.engine).args(["rm", &c.cid]),
                                "Failed to remove service container",
                            )?;
                        }
                    }
                    if op == "remove" {
                        if let Ok(label) = run(
                            docker(&self.engine).args([
                                "network",
                                "inspect",
                                "-f",
                                r#"{{index .Labels "io.branchquay.instance"}}"#,
                                &item.network(),
                            ]),
                            "No network",
                        ) {
                            if label == item.id {
                                let _ = run(
                                    docker(&self.engine).args(["network", "rm", &item.network()]),
                                    "Network in use",
                                );
                            }
                        }
                        if preset(&item.kind, &item.version)?.persistent {
                            items[index].archived = true;
                        } else {
                            items.remove(index);
                        }
                    }
                }
                _ => bail!("Unknown service operation"),
            }
            self.store(&items)?;
        }
        self.update(&items, &inventory(&self.engine)?);
        Ok(json!({}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn sample() -> Instance {
        Instance {
            id: random().unwrap(),
            kind: "postgres".into(),
            name: "example".into(),
            port: 5432,
            web_port: None,
            version: "17".into(),
            password: Some(random().unwrap()),
            archived: false,
        }
    }

    #[test]
    fn logs_require_active_registry_record_and_owned_inventory() {
        let item = sample();
        let id = item.id.clone();
        let mut inventory = HashMap::new();
        assert!(log_container(&[item], &inventory, &id).is_err());
        let mut item = sample();
        let id = item.id.clone();
        inventory.insert(
            id.clone(),
            Container {
                cid: "a".repeat(64),
                status: "running".into(),
            },
        );
        assert_eq!(
            log_container(std::slice::from_ref(&item), &inventory, &id)
                .unwrap()
                .cid,
            "a".repeat(64)
        );
        item.archived = true;
        assert!(log_container(&[item], &inventory, &id).is_err());
        assert!(log_container(&[], &inventory, "unknown").is_err());
    }
    #[test]
    fn credentials_are_private_and_never_listed() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Services::new(dir.path().into());
        let item = sample();
        let password = item.password.clone().unwrap();
        let id = item.id.clone();
        store.store(&[item])?;
        let mode = fs::metadata(dir.path().join("instances.json"))?
            .permissions()
            .mode();
        assert_eq!(mode & 0o077, 0);
        let loaded = store.load()?;
        assert!(!loaded[0].info(None)?.to_string().contains(&password));
        assert_eq!(
            store.handle("credentials", json!({"id":id}))?["password"],
            password
        );
        Ok(())
    }
    #[test]
    fn overlapping_desktop_and_web_reads_do_not_block_each_other() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let store = Services::new(dir.path().into());
        let item = sample();
        let id = item.id.clone();
        store.store(&[item])?;
        let lock = File::create_new(dir.path().join("instances.lock"))?;
        lock.try_lock_shared()?;
        let list = store.handle("list", json!({}))?;
        assert_eq!(list["instances"][0]["id"], id);
        assert!(store.handle("credentials", json!({"id":id}))?["username"].is_string());
        assert!(store
            .handle("stop", json!({"id":"absent"}))
            .unwrap_err()
            .to_string()
            .contains("operation is in progress"));
        Ok(())
    }

    #[test]
    fn service_names_and_tags_are_allowlisted() {
        assert!(preset("postgres", "17").is_ok());
        assert!(preset("postgres", "latest").is_err());
        assert!(preset("other/redis", "7-alpine").is_err());
        assert!(preset("redis", "--help").is_err());
    }
    #[test]
    fn a_stopped_instance_keeps_its_port() -> Result<()> {
        let mut item = sample();
        item.port = available(0, &[])?.local_addr()?.port();
        assert!(available(item.port, &[item]).is_err());
        Ok(())
    }
}
