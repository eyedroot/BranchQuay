use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{Read, Seek, SeekFrom};
use std::net::TcpListener;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use crate::{containers::Launch, engine::Engine, Project};

struct Running {
    engine: Engine,
    child: Option<Child>,
    gateway: Option<crate::gateway::Gateway>,
    runtime: String,
    path: PathBuf,
    resource: String,
    port: u16,
    log: PathBuf,
    owned: bool,
    exited: bool,
    _directory: tempfile::TempDir,
}

#[derive(Default)]
pub struct Manager {
    startup_log: String,
    running: HashMap<String, Running>,
}

fn free_port() -> Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

fn command_in(engine: &Engine, path: &Path, program: &str, args: &[&str]) -> Result<()> {
    let mut command = Command::new(program);
    engine.configure(&mut command);
    let output = command
        .current_dir(path)
        .args(args)
        .output()
        .with_context(|| format!("could not run {program}"))?;
    if !output.status.success() {
        bail!("{program} exited with {}", output.status);
    }
    Ok(())
}

#[derive(Debug)]
struct Mapping {
    service: String,
    target: u16,
    published: Option<u16>,
}

fn compose_port(config: &serde_json::Value, requested: u16) -> Result<Mapping> {
    let number = |v: &serde_json::Value| {
        v.as_str()
            .and_then(|s| s.parse::<u16>().ok())
            .or_else(|| v.as_u64().and_then(|n| u16::try_from(n).ok()))
            .filter(|n| *n != 0)
    };
    let mut ports = vec![];
    for (name, service) in config["services"]
        .as_object()
        .context("No Compose services")?
    {
        for port in service["ports"].as_array().into_iter().flatten() {
            if port["protocol"] == "udp" {
                continue;
            }
            let published = number(&port["published"]);
            if requested != 0 && published != Some(requested) {
                continue;
            }
            let Some(target) = number(&port["target"]) else {
                continue;
            };
            ports.push(Mapping {
                service: name.clone(),
                target,
                published,
            });
        }
    }
    anyhow::ensure!(
        ports.len() == 1,
        "Set a single published HTTP port in branchquay.toml matching the Compose web service"
    );
    let mapping = ports.pop().unwrap();
    if let Some(nets) = config["services"][&mapping.service]["networks"].as_object() {
        if !nets.is_empty()
            && nets
                .keys()
                .all(|net| config["networks"][net]["internal"] == true)
        {
            bail!("{} only uses internal networks. Connect the web service to a network with host access and publish its port on 127.0.0.1.",mapping.service);
        }
    }
    Ok(mapping)
}

fn start_compose(p: &Project, resource: &str, launch: &Launch, log: &Path) -> Result<u16> {
    let compose = || {
        let mut cmd = launch.engine.command();
        cmd.current_dir(&p.path).args(["compose", "-p", resource]);
        cmd
    };
    let config = compose().args(["config", "--format", "json"]).output()?;
    anyhow::ensure!(config.status.success(),"Could not read Compose configuration. Check the project files and Docker Compose installation.");
    let mapping = compose_port(&serde_json::from_slice(&config.stdout)?, p.port)?;
    if let Some(port) = mapping.published {
        TcpListener::bind(("127.0.0.1", port))
            .with_context(|| format!("Compose HTTP port {port} already in use"))?;
    }
    let start = || -> Result<u16> {
        launch.execute(
            compose().args(["up", "-d", "--wait", "--wait-timeout", "60"]),
            log,
            "Compose up",
        )?;
        let binding = compose()
            .args(["port", &mapping.service, &mapping.target.to_string()])
            .output()?;
        let text = String::from_utf8_lossy(&binding.stdout);
        let address = text
            .lines()
            .filter_map(|s| s.parse::<std::net::SocketAddr>().ok())
            .find(|a| {
                (a.ip().is_loopback() || a.ip().is_unspecified())
                    && a.is_ipv4()
                    && mapping.published.is_none_or(|n| a.port() == n)
            });
        anyhow::ensure!(
            binding.status.success() && address.is_some(),
            "{} has no HTTP port on 127.0.0.1. Check Compose port and network settings.",
            mapping.service
        );
        Ok(address.unwrap().port())
    };
    start().inspect_err(|_| {
        let _ = compose()
            .arg("stop")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    })
}

fn supabase_port(engine: &Engine, path: &Path) -> Option<u16> {
    let mut cmd = Command::new("supabase");
    engine.configure(&mut cmd);
    let output = cmd
        .current_dir(path)
        .args(["status", "-o", "json"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let status: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let url = status.get("API_URL")?.as_str()?;
    let authority = url.split_once("://")?.1.split('/').next()?;
    authority.rsplit_once(':')?.1.parse().ok()
}

pub(crate) fn safe_log(text: &str) -> String {
    text.lines()
        .map(|line| {
            let lower = line.to_ascii_lowercase();
            if [
                "password",
                "secret",
                "token",
                "api_key",
                "apikey",
                "authorization",
                "service_role",
                "anon_key",
                "bearer ",
            ]
            .iter()
            .any(|word| lower.contains(word))
            {
                "[redacted]"
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

const LOG_BYTES: usize = 65536;

fn bounded_stream(mut stream: impl Read) -> Vec<u8> {
    let mut tail = Vec::new();
    let mut buffer = [0; 8192];
    let mut truncated = false;
    while let Ok(n) = stream.read(&mut buffer) {
        if n == 0 {
            break;
        }
        tail.extend_from_slice(&buffer[..n]);
        if tail.len() > LOG_BYTES {
            tail.drain(..tail.len() - LOG_BYTES);
            truncated = true;
        }
    }
    if truncated {
        if let Some(end) = tail.iter().position(|b| *b == b'\n') {
            tail.drain(..=end);
        } else {
            tail.clear();
        }
    }
    tail
}
fn clean_container_log(text: &str, password: Option<&str>) -> String {
    let filtered = text
        .lines()
        .map(|line| {
            if password.is_some_and(|p| !p.is_empty() && line.contains(p)) {
                "[redacted]"
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let clean = safe_log(&filtered);
    let lines: Vec<_> = clean.lines().rev().take(200).collect();
    let mut result = lines.into_iter().rev().collect::<Vec<_>>().join("\n");
    if result.len() > LOG_BYTES {
        let cutoff = result.len() - LOG_BYTES;
        let cutoff = (cutoff..result.len())
            .find(|&i| result.is_char_boundary(i))
            .unwrap_or(result.len());
        let next = result[cutoff..]
            .find('\n')
            .map(|i| cutoff + i + 1)
            .unwrap_or(result.len());
        result = result[next..].to_owned();
    }
    result
}
pub(crate) fn container_log(mut command: Command, password: Option<&str>) -> Result<String> {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("Docker CLI unavailable")?;
    let stdout = child.stdout.take().context("Missing Docker output")?;
    let stderr = child.stderr.take().context("Missing Docker output")?;
    let out = std::thread::spawn(move || bounded_stream(stdout));
    let err = std::thread::spawn(move || bounded_stream(stderr));
    let status = child.wait().context("Docker logs failed")?;
    let mut bytes = out
        .join()
        .map_err(|_| anyhow::anyhow!("Docker logs failed"))?;
    bytes.extend(
        err.join()
            .map_err(|_| anyhow::anyhow!("Docker logs failed"))?,
    );
    anyhow::ensure!(status.success(), "Docker logs failed");
    Ok(clean_container_log(
        &String::from_utf8_lossy(&bytes),
        password,
    ))
}
fn log_command(running: &Running) -> Option<Command> {
    let mut command = running.engine.command();
    match running.runtime.as_str() {
        "docker" | "docker-php" | "docker-php-mix" => {
            command.args(["logs", "--tail", "200", &running.resource]);
        }
        "compose" => {
            command.current_dir(&running.path).args([
                "compose",
                "-p",
                &running.resource,
                "logs",
                "--no-color",
                "--tail",
                "200",
            ]);
        }
        _ => return None,
    }
    Some(command)
}

fn read_tail(path: &Path) -> String {
    let Ok(mut file) = fs::File::open(path) else {
        return String::new();
    };
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    let _ = file.seek(SeekFrom::Start(size.saturating_sub(65536)));
    let mut bytes = Vec::new();
    let _ = file.take(65536).read_to_end(&mut bytes);
    safe_log(&String::from_utf8_lossy(&bytes))
}

fn resource_name(id: &str) -> Result<String> {
    if id.is_empty()
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        bail!("invalid project id");
    }
    Ok(format!("branchquay-{id}"))
}

impl Manager {
    pub fn start(&mut self, p: &Project, launch: &Launch) -> Result<u16> {
        if let Some(port) = self.port(&p.id) {
            return Ok(port);
        }
        let mut resource = format!(
            "{}-{}",
            resource_name(&p.id)?.to_ascii_lowercase(),
            std::process::id()
        );
        let directory = tempfile::Builder::new().prefix("branchquay-").tempdir()?;
        let log = directory.path().join("process.log");
        let mut child = None;
        let mut owned = true;
        let port = match p.runtime.as_str() {
            "process" => {
                let port = if p.port == 0 {
                    free_port()?
                } else {
                    TcpListener::bind(("127.0.0.1", p.port))
                        .context("Requested port is already in use")?;
                    p.port
                };
                let (program, args) = p
                    .command
                    .split_first()
                    .context("process command is empty")?;
                let mut command = Command::new(program);
                crate::node::configure(p, &mut command, launch.ca, launch.url, directory.path())?;
                command
                    .current_dir(&p.path)
                    .args(
                        args.iter()
                            .map(|arg| arg.replace("{port}", &port.to_string())),
                    )
                    .envs(&launch.env)
                    .env("PORT", port.to_string())
                    .stdin(Stdio::null());
                let mut options = OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                options.mode(0o600);

                let output = options.open(&log)?;
                command
                    .stdout(Stdio::from(output.try_clone()?))
                    .stderr(Stdio::from(output));
                #[cfg(unix)]
                command.process_group(0);
                child = Some(
                    command
                        .spawn()
                        .with_context(|| format!("could not start {program}"))?,
                );
                port
            }
            "docker" | "docker-php" | "docker-php-mix" => {
                if p.port == 0 {
                    bail!("Set the container HTTP port in branchquay.toml or expose a single TCP port");
                }
                let port = free_port()?;
                resource = launch
                    .container(p, &resource, &log, port)
                    .inspect_err(|_| self.startup_log = read_tail(&log))?;
                port
            }
            "compose" => start_compose(p, &resource, launch, &log)
                .inspect_err(|_| self.startup_log = read_tail(&log))?,
            "supabase" => {
                if let Some(port) = supabase_port(launch.engine, &p.path) {
                    owned = false;
                    port
                } else {
                    command_in(launch.engine, &p.path, "supabase", &["start"])?;
                    supabase_port(launch.engine, &p.path).unwrap_or(if p.port == 0 {
                        54321
                    } else {
                        p.port
                    })
                }
            }

            "external" => p.port,
            other => bail!("unsupported runtime: {other}"),
        };
        let resource = if p.runtime == "supabase" {
            fs::read_to_string(p.path.join("supabase/config.toml"))
                .ok()
                .and_then(|s| s.parse::<toml::Value>().ok())
                .and_then(|v| Some(v.get("project_id")?.as_str()?.to_owned()))
                .filter(|s| !s.is_empty())
                .unwrap_or(resource)
        } else {
            resource
        };
        self.running.insert(
            p.id.clone(),
            Running {
                engine: launch.engine.clone(),
                child,
                gateway: None,
                runtime: p.runtime.clone(),
                path: p.path.clone(),
                resource,
                port,
                log,
                owned,
                exited: false,
                _directory: directory,
            },
        );
        Ok(port)
    }

    pub fn route(
        &mut self,
        p: &Project,
        launch: &Launch,
        shared: &std::sync::Arc<std::sync::Mutex<crate::State>>,
    ) -> Result<()> {
        let site = self
            .running
            .get_mut(&p.id)
            .context("Missing source container")?;
        site.gateway = Some(crate::gateway::Gateway::start(
            launch,
            p,
            &site.resource,
            &site.log,
            shared,
        )?);
        Ok(())
    }

    pub fn detach(&mut self, id: &str) -> Option<Manager> {
        let mut pending = Manager::default();
        pending.running.insert(id.into(), self.running.remove(id)?);
        Some(pending)
    }

    pub fn adopt(&mut self, other: &mut Manager) {
        self.running.extend(other.running.drain());
    }
    pub fn wait_ready(
        &mut self,
        p: &Project,
        closing: &std::sync::atomic::AtomicBool,
    ) -> Result<()> {
        if p.worker_of.is_some() || matches!(p.runtime.as_str(), "external" | "supabase") {
            return Ok(());
        }
        let running = self.running.get_mut(&p.id).context("Missing runtime")?;
        let until = Instant::now() + Duration::from_secs(30);
        let mut next_check = Instant::now();
        let mut healthy = false;
        loop {
            if closing.load(std::sync::atomic::Ordering::Relaxed) {
                bail!("Startup cancelled")
            }
            if let Some(child) = &mut running.child {
                if let Some(status) = child.try_wait()? {
                    let log = read_tail(&running.log);
                    let reason =
                        if log.contains("EADDRINUSE") || log.contains("Address already in use") {
                            "A configured port is already in use"
                        } else if log.contains("Cannot find module")
                            || log.contains("command not found")
                        {
                            "Install project dependencies and check the launch command"
                        } else {
                            "The process exited before listening"
                        };
                    bail!("{}: {} ({status}). Check the project log.", p.name, reason);
                }
            }
            if matches!(
                p.runtime.as_str(),
                "docker" | "docker-php" | "docker-php-mix"
            ) && Instant::now() >= next_check
            {
                let state = running
                    .engine
                    .command()
                    .args([
                        "inspect",
                        "-f",
                        "{{.State.Running}} {{if .State.Health}}{{.State.Health.Status}}{{end}}",
                        &running.resource,
                    ])
                    .output()?;
                let info = String::from_utf8_lossy(&state.stdout);
                if !state.status.success() || !info.starts_with("true") {
                    bail!(
                        "{} exited before opening its HTTP port. Check the container log.",
                        p.name
                    )
                }
                healthy = !info.contains("starting") && !info.contains("unhealthy");
                if healthy && matches!(p.runtime.as_str(), "docker-php" | "docker-php-mix") {
                    healthy = running
                        .engine
                        .command()
                        .args([
                            "exec",
                            &running.resource,
                            "php",
                            "-r",
                            &format!("exit(@fsockopen('127.0.0.1',{}) ? 0 : 1);", p.port),
                        ])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .status()?
                        .success();
                }
                next_check = Instant::now() + Duration::from_millis(500);
            }
            if (healthy
                || !matches!(
                    p.runtime.as_str(),
                    "docker" | "docker-php" | "docker-php-mix"
                ))
                && std::net::TcpStream::connect_timeout(
                    &std::net::SocketAddr::from(([127, 0, 0, 1], running.port)),
                    Duration::from_millis(200),
                )
                .is_ok()
            {
                return Ok(());
            }
            if Instant::now() >= until {
                bail!("{} did not open port {} within 30 seconds. Check the listening address and project log.",p.name,running.port)
            }
            std::thread::sleep(Duration::from_millis(75));
        }
    }
    pub fn mark_exited(&mut self, id: &str, resource: &str) -> bool {
        if let Some(running) = self.running.get_mut(id) {
            if running.resource == resource && !running.exited {
                running.exited = true;
                return true;
            }
        }
        false
    }

    pub fn clear_exited(&mut self, id: &str) -> Result<()> {
        if self.running.get(id).is_some_and(|r| r.exited) {
            self.stop(id)?;
        }
        Ok(())
    }

    pub fn scopes(&self) -> crate::monitor::Scopes {
        let mut scopes: Vec<_> = self
            .running
            .iter()
            .filter(|(_, r)| {
                !r.exited
                    && matches!(
                        r.runtime.as_str(),
                        "docker" | "docker-php" | "docker-php-mix" | "compose" | "supabase"
                    )
            })
            .map(|(id, r)| (id.clone(), r.runtime.clone(), r.resource.clone()))
            .collect();
        scopes.sort_unstable();
        scopes
    }

    pub fn port(&mut self, id: &str) -> Option<u16> {
        let running = self.running.get_mut(id)?;
        if running.gateway.as_mut().is_some_and(|g| g.exited()) {
            running.exited = true;
        }
        if running.exited {
            return None;
        }
        if let Some(child) = &mut running.child {
            if child.try_wait().ok().flatten().is_some() {
                return None;
            }
        }
        Some(running.port)
    }

    pub fn stop(&mut self, id: &str) -> Result<()> {
        let Some(mut running) = self.running.remove(id) else {
            return Ok(());
        };
        let result = match running.runtime.as_str() {
            "process" => {
                if let Some(child) = &mut running.child {
                    if child.try_wait()?.is_none() {
                        #[cfg(unix)]
                        unsafe {
                            libc::kill(-(child.id() as i32), libc::SIGTERM);
                        }
                        #[cfg(not(unix))]
                        child.kill()?;
                        let deadline = Instant::now() + Duration::from_secs(2);
                        while child.try_wait()?.is_none() && Instant::now() < deadline {
                            std::thread::sleep(Duration::from_millis(20));
                        }
                        if child.try_wait()?.is_none() {
                            #[cfg(unix)]
                            unsafe {
                                libc::kill(-(child.id() as i32), libc::SIGKILL);
                            }
                            #[cfg(not(unix))]
                            child.kill()?;
                            child.wait()?;
                        }
                    }
                }
                Ok(())
            }
            "docker" | "docker-php" | "docker-php-mix" => command_in(
                &running.engine,
                &running.path,
                "docker",
                &["rm", "-f", &running.resource],
            ),
            "compose" => command_in(
                &running.engine,
                &running.path,
                "docker",
                &["compose", "-p", &running.resource, "stop"],
            ),
            "supabase" if running.owned => {
                if let Some(shared) = self
                    .running
                    .values_mut()
                    .find(|other| other.runtime == "supabase" && other.port == running.port)
                {
                    shared.owned = true;
                    shared.path = running.path.clone();
                    Ok(())
                } else {
                    command_in(&running.engine, &running.path, "supabase", &["stop"])
                }
            }
            _ => Ok(()),
        };
        if result.is_err() {
            self.running.insert(id.to_string(), running);
        }
        result
    }

    pub fn logs(&self, id: &str) -> String {
        let Some(running) = self.running.get(id) else {
            return self.startup_log.clone();
        };
        match log_command(running) {
            Some(command) => container_log(command, None).unwrap_or_default(),
            None => read_tail(&running.log),
        }
    }
}

impl Drop for Manager {
    fn drop(&mut self) {
        let ids: Vec<_> = self.running.keys().cloned().collect();
        for id in ids {
            let _ = self.stop(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compose_requires_reachable_ports_even_when_declared() {
        let mut config = serde_json::json!({"services":{"web":{"ports":[{"target":8080,"published":"52100"}],"networks":{"private":{}}}},"networks":{"private":{"internal":true}}});
        assert!(compose_port(&config, 52100)
            .unwrap_err()
            .to_string()
            .contains("internal networks"));
        config["services"]["web"]["networks"]["public"] = serde_json::json!({});
        assert_eq!(compose_port(&config, 0).unwrap().published, Some(52100));
        assert!(compose_port(&config, 5000).is_err());
        config["services"]["web"]["ports"][0]["published"] = serde_json::Value::Null;
        let auto = compose_port(&config, 0).unwrap();
        assert_eq!(auto.published, None);
        assert_eq!(auto.target, 8080);
    }
    #[test]
    fn docker_log_output_is_bounded_and_redacted() {
        let input = format!(
            "{}\npassword=private\nplain secret-value\nlast",
            "line\n".repeat(250)
        );
        let output = clean_container_log(&input, Some("secret-value"));
        assert!(!output.contains("private"));
        assert!(!output.contains("secret-value"));
        assert!(output.lines().count() <= 200);
        assert!(output.len() <= 65536);
        assert!(output.ends_with("last"));
    }
    #[test]
    fn container_log_collects_and_redacts_both_streams() {
        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            "printf 'ready\nvalue=syntheticpass\n'; printf 'Authorization: Bearer abc\n' >&2",
        ]);
        let output = container_log(command, Some("syntheticpass")).unwrap();
        assert!(output.contains("ready"));
        assert!(!output.contains("syntheticpass"));
        assert!(!output.contains("Bearer abc"));
    }
    #[test]
    fn container_logs_target_the_running_resource_and_compose_directory() {
        let dir = tempfile::tempdir().unwrap();
        let running = Running {
            gateway: None,
            engine: Engine::default(),
            child: None,
            runtime: "compose".into(),
            path: dir.path().into(),
            resource: "branchquay-test-42".into(),
            port: 1,
            log: dir.path().join("log"),
            owned: true,
            exited: false,
            _directory: tempfile::tempdir().unwrap(),
        };
        let cmd = log_command(&running).unwrap();
        assert_eq!(cmd.get_current_dir(), Some(dir.path()));
        let args: Vec<_> = cmd
            .get_args()
            .map(|x| x.to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            args,
            [
                "compose",
                "-p",
                "branchquay-test-42",
                "logs",
                "--no-color",
                "--tail",
                "200"
            ]
        );
        let standalone = Running {
            runtime: "docker".into(),
            ..running
        };
        let command = log_command(&standalone).unwrap();
        assert_eq!(command.get_program(), "docker");
        assert_eq!(command.get_current_dir(), None);
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            ["logs", "--tail", "200", "branchquay-test-42"]
        );
    }
    #[test]
    fn identifiers_cannot_escape_resource_names() {
        assert!(resource_name("a/../b").is_err());
        assert_eq!(resource_name("abc-123").unwrap(), "branchquay-abc-123");
    }
    #[test]
    fn sensitive_log_lines_are_hidden() {
        assert_eq!(
            safe_log("ready\nservice_role=secret\nAuthorization: Bearer abc"),
            "ready\n[redacted]\n[redacted]"
        );
    }
    #[test]
    fn process_receives_dynamic_port_and_can_stop() {
        let dir = tempfile::tempdir().unwrap();
        let project = Project {
            id: "test".into(),
            path: dir.path().into(),
            runtime: "process".into(),
            command: vec!["/bin/sh".into(), "-c".into(), "echo $PORT; sleep 30".into()],
            ..Default::default()
        };
        let mut manager = Manager::default();
        let port = manager
            .start(
                &project,
                &Launch {
                    engine: &Engine::default(),
                    closing: &std::sync::atomic::AtomicBool::new(false),
                    url: "",
                    ca: None,
                    gateway_ca: None,
                    env: Default::default(),
                },
            )
            .unwrap();
        assert_ne!(port, 0);
        for _ in 0..50 {
            if manager.logs("test").contains(&port.to_string()) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(manager.logs("test").contains(&port.to_string()));
        manager.stop("test").unwrap();
        assert_eq!(manager.port("test"), None);
    }
}
