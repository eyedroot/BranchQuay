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

use crate::Project;

struct Running {
    child: Option<Child>,
    runtime: String,
    path: PathBuf,
    resource: String,
    port: u16,
    log: PathBuf,
    owned: bool,
    _directory: tempfile::TempDir,
}

#[derive(Default)]
pub struct Manager {
    running: HashMap<String, Running>,
}

fn free_port() -> Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

fn command_in(path: &Path, program: &str, args: &[&str]) -> Result<()> {
    let output = Command::new(program)
        .current_dir(path)
        .args(args)
        .output()
        .with_context(|| format!("could not run {program}"))?;
    if !output.status.success() {
        bail!("{program} exited with {}", output.status);
    }
    Ok(())
}

fn compose_port(config: &serde_json::Value) -> Result<u16> {
    let mut ports = vec![];
    for service in config["services"]
        .as_object()
        .context("No Compose services")?
        .values()
    {
        for port in service["ports"].as_array().into_iter().flatten() {
            if port["protocol"] == "udp" {
                continue;
            }
            let value = &port["published"];
            if let Some(n) = value
                .as_str()
                .and_then(|s| s.parse::<u16>().ok())
                .or_else(|| value.as_u64().and_then(|n| u16::try_from(n).ok()))
                .filter(|n| *n != 0)
            {
                ports.push(n);
            }
        }
    }
    match ports.as_slice() {
        [n] => Ok(*n),
        _ => bail!("Set the published HTTP port in branchquay.toml"),
    }
}

fn supabase_port(path: &Path) -> Option<u16> {
    let output = Command::new("supabase")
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
    let mut command = Command::new("docker");
    match running.runtime.as_str() {
        "docker" => {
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
    pub fn start(&mut self, p: &Project) -> Result<u16> {
        if let Some(port) = self.port(&p.id) {
            return Ok(port);
        }
        let resource = format!(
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
                command
                    .current_dir(&p.path)
                    .args(
                        args.iter()
                            .map(|arg| arg.replace("{port}", &port.to_string())),
                    )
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
            "docker" => {
                if p.port == 0 {
                    bail!("Docker container port must be specified");
                }
                let port = free_port()?;
                command_in(&p.path, "docker", &["build", "-t", &resource, "."])?;
                let mapping = format!("127.0.0.1:{port}:{}", p.port);
                command_in(
                    &p.path,
                    "docker",
                    &["run", "-d", "--name", &resource, "-p", &mapping, &resource],
                )?;
                port
            }
            "compose" => {
                let port = if p.port != 0 {
                    p.port
                } else {
                    let config = Command::new("docker")
                        .current_dir(&p.path)
                        .args(["compose", "-p", &resource, "config", "--format", "json"])
                        .output()?;
                    anyhow::ensure!(config.status.success(), "Invalid Compose configuration");
                    compose_port(&serde_json::from_slice(&config.stdout)?)?
                };
                command_in(&p.path, "docker", &["compose", "-p", &resource, "up", "-d"])?;
                port
            }
            "supabase" => {
                if let Some(port) = supabase_port(&p.path) {
                    owned = false;
                    port
                } else {
                    command_in(&p.path, "supabase", &["start"])?;
                    supabase_port(&p.path).unwrap_or(if p.port == 0 { 54321 } else { p.port })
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
                child,
                runtime: p.runtime.clone(),
                path: p.path.clone(),
                resource,
                port,
                log,
                owned,
                _directory: directory,
            },
        );
        Ok(port)
    }

    pub fn scopes(&self) -> crate::monitor::Scopes {
        let mut scopes: Vec<_> = self
            .running
            .iter()
            .filter(|(_, r)| matches!(r.runtime.as_str(), "docker" | "compose" | "supabase"))
            .map(|(id, r)| (id.clone(), r.runtime.clone(), r.resource.clone()))
            .collect();
        scopes.sort_unstable();
        scopes
    }

    pub fn port(&mut self, id: &str) -> Option<u16> {
        let running = self.running.get_mut(id)?;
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
            "docker" => command_in(&running.path, "docker", &["rm", "-f", &running.resource]),
            "compose" => command_in(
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
                    command_in(&running.path, "supabase", &["stop"])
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
            return String::new();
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
            child: None,
            runtime: "compose".into(),
            path: dir.path().into(),
            resource: "branchquay-test-42".into(),
            port: 1,
            log: dir.path().join("log"),
            owned: true,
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
        let port = manager.start(&project).unwrap();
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
