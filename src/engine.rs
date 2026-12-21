use anyhow::{bail, ensure, Context, Result};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    env,
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Launcher {
    Colima,
    App(PathBuf),
}

fn colima_maximum() -> (u64, u64) {
    #[cfg(target_os = "macos")]
    {
        static MAXIMUM: std::sync::LazyLock<(u64, u64)> = std::sync::LazyLock::new(|| {
            let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u64);
            let bytes = Command::new("/usr/sbin/sysctl")
                .args(["-n", "hw.memsize"])
                .output()
                .ok()
                .filter(|out| out.status.success())
                .and_then(|out| String::from_utf8(out.stdout).ok())
                .and_then(|text| text.trim().parse::<u64>().ok())
                .unwrap_or(0);
            // Leave at least a quarter of physical memory for macOS and other processes.
            (cores.min(32), ((bytes / 4 * 3) >> 30).min(64))
        });
        *MAXIMUM
    }
    #[cfg(not(target_os = "macos"))]
    {
        (32, 64)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Engine {
    pub id: String,
    pub name: String,
    host: String,
    launcher: Option<Launcher>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::local("default", "Docker", "unix:///var/run/docker.sock")
    }
}

impl Engine {
    fn local(id: &str, name: &str, host: &str) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            host: host.into(),
            launcher: None,
        }
    }

    fn socket(&self) -> &Path {
        Path::new(self.host.trim_start_matches("unix://"))
    }

    fn present(&self) -> bool {
        self.socket()
            .metadata()
            .is_ok_and(|m| m.file_type().is_socket())
    }

    pub fn key(&self) -> String {
        format!("{:x}", Sha256::digest(self.host.as_bytes()))
    }

    // Pin the local socket even when another terminal switches its default Docker context.
    pub fn configure(&self, cmd: &mut Command) {
        cmd.env_remove("DOCKER_CONTEXT")
            .env_remove("DOCKER_TLS_VERIFY")
            .env_remove("DOCKER_CERT_PATH")
            .env_remove("BUILDX_BUILDER")
            .env("DOCKER_HOST", &self.host);
    }

    pub fn command(&self) -> Command {
        let mut cmd = Command::new("docker");
        self.configure(&mut cmd);
        cmd
    }

    fn describe(&self) -> Value {
        json!({"id":self.id, "name":self.name, "can_start":self.launcher.is_some(),
            "can_configure":matches!(self.launcher,Some(Launcher::Colima))})
    }

    pub fn limits(&self) -> Option<Value> {
        let out = self
            .command()
            .args(["info", "--format", "{{.NCPU}} {{.MemTotal}}"])
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = String::from_utf8(out.stdout).ok()?;
        let (cpu, bytes) = text.trim().split_once(' ')?;
        let cpu = cpu.parse::<u32>().ok()?;
        let bytes = bytes.parse::<u64>().ok()?;
        Some(json!({"cpu":cpu,"memory_bytes":bytes}))
    }

    fn online(&self) -> bool {
        self.command()
            .args(["version", "--format", "{{.Server.Version}}"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success())
    }

    pub fn start(&self, input: &Value, closing: &std::sync::atomic::AtomicBool) -> Result<()> {
        let launcher = self
            .launcher
            .as_ref()
            .context("Start this Docker engine manually")?;
        ensure!(!self.online(), "Docker engine is already running");
        let mut command = match launcher {
            Launcher::Colima => {
                let mut cmd = Command::new("colima");
                cmd.args(["start", "--activate=false"]);
                if input.get("cpu").is_some() || input.get("memory").is_some() {
                    let cpu = input["cpu"].as_u64().context("Specify CPU cores")?;
                    let memory = input["memory"].as_u64().context("Specify memory in GiB")?;
                    let (max_cpu, max_memory) = colima_maximum();
                    ensure!(max_memory > 0, "Could not determine available host memory");
                    ensure!(
                        (1..=max_cpu).contains(&cpu) && (1..=max_memory).contains(&memory),
                        "Colima requires 1–{max_cpu} CPUs and 1–{max_memory} GiB of memory on this host"
                    );
                    cmd.args(["--cpu", &cpu.to_string(), "--memory", &memory.to_string()]);
                }
                cmd
            }
            Launcher::App(app) => {
                ensure!(
                    input.get("cpu").is_none() && input.get("memory").is_none(),
                    "Resource limits require Colima"
                );
                let mut cmd = Command::new("/usr/bin/open");
                cmd.arg("-g").arg(app);
                cmd
            }
        };
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let deadline = Instant::now() + Duration::from_secs(180);
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if closing.load(std::sync::atomic::Ordering::Relaxed) || Instant::now() >= deadline {
                let _ = child.kill();
                let _ = child.wait();
                bail!("Docker engine launch cancelled or timed out");
            }
            std::thread::sleep(Duration::from_millis(250));
        };
        ensure!(
            status.success(),
            "Could not start {}. Check the engine's own logs.",
            self.name
        );
        let until = Instant::now() + Duration::from_secs(90);
        while Instant::now() < until && !closing.load(std::sync::atomic::Ordering::Relaxed) {
            if self.online() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        bail!(
            "{} did not become ready. Check the engine and refresh.",
            self.name
        )
    }
}

pub(crate) struct Catalog {
    pub current: Engine,
    options: Vec<Engine>,
    automatic: bool,
}

impl Catalog {
    pub fn discover(choice: Option<&str>) -> Self {
        let lines = Command::new("docker")
            .args([
                "context",
                "ls",
                "--format",
                "{{.Name}}\t{{.DockerEndpoint}}\t{{.Current}}",
            ])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        let mut options = vec![];
        let mut current = None;
        for line in lines.lines() {
            let mut fields = line.split('\t');
            let (Some(id), Some(host), Some(active)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            if id == "auto" || id.is_empty() || !host.starts_with("unix:///") {
                continue;
            }
            if active == "true" {
                current = Some(id.to_owned())
            }
            options.push(Engine::local(id, id, host));
        }
        if let Ok(host) = env::var("DOCKER_HOST") {
            if host.starts_with("unix:///") && env::var_os("DOCKER_CONTEXT").is_none() {
                current = Some(if let Some(s) = options.iter().find(|e| e.host == host) {
                    s.id.clone()
                } else {
                    options.push(Engine::local("environment", "Docker (DOCKER_HOST)", &host));
                    "environment".to_owned()
                });
            }
        }
        let home = PathBuf::from(env::var_os("HOME").unwrap_or_default());
        let colima = env::var_os("PATH")
            .is_some_and(|p| env::split_paths(&p).any(|path| path.join("colima").is_file()));
        let mac_app = |app: &str| {
            [PathBuf::from("/Applications"), home.join("Applications")]
                .into_iter()
                .map(|dir| dir.join(app))
                .find(|p| p.is_dir())
                .map(Launcher::App)
        };
        let colima_dir = env::var_os("COLIMA_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join(".colima"));
        for (id, name, path, launcher) in [
            (
                "colima",
                "Colima",
                colima_dir.join("default/docker.sock"),
                colima.then_some(Launcher::Colima),
            ),
            (
                "orbstack",
                "OrbStack",
                home.join(".orbstack/run/docker.sock"),
                mac_app("OrbStack.app"),
            ),
            (
                "desktop-linux",
                "Docker Desktop",
                home.join(".docker/run/docker.sock"),
                mac_app("Docker.app"),
            ),
        ] {
            let host = format!("unix://{}", path.display());
            if let Some(option) = options.iter_mut().find(|e| e.host == host) {
                option.name = name.into();
                option.launcher = launcher;
            } else if (launcher.is_some() || path.exists()) && !options.iter().any(|e| e.id == id) {
                let mut option = Engine::local(id, name, &host);
                option.launcher = launcher;
                options.push(option);
            }
        }
        if options.is_empty() {
            options.push(Engine::default())
        }
        let automatic = choice.is_none();
        let active = options.iter().find(|e| Some(&e.id) == current.as_ref());
        let selected = if let Some(id) = choice {
            options.iter().find(|e| e.id == id)
        } else {
            active
                .filter(|e| e.id != "default" || e.present())
                .or_else(|| options.iter().find(|e| e.present()))
                .or_else(|| options.iter().find(|e| e.launcher.is_some()))
                .or(active)
                .or_else(|| options.first())
        };
        let current = selected.cloned().unwrap_or_else(|| {
            Engine::local(
                choice.unwrap_or_default(),
                "Unavailable context",
                "unix:///dev/null",
            )
        });
        Self {
            current,
            options,
            automatic,
        }
    }
    pub fn known(&self) -> bool {
        self.options.contains(&self.current)
    }
    pub fn describe(&self) -> Value {
        let mut v = self.current.describe();
        v["automatic"] = json!(self.automatic);
        v["options"] = Value::Array(self.options.iter().map(Engine::describe).collect());
        if matches!(self.current.launcher, Some(Launcher::Colima)) {
            let (max_cpu, max_memory) = colima_maximum();
            v["presets"] = Value::Array(
                [(2, 4), (4, 8), (8, 16)]
                    .into_iter()
                    .filter(|&(cpu, memory)| cpu <= max_cpu && memory <= max_memory)
                    .map(|(cpu, memory)| json!({"cpu":cpu, "memory":memory}))
                    .collect(),
            );
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn commands_are_pinned_without_mutating_the_parent() {
        let engine = Engine::local("test", "Test", "unix:///tmp/engine.sock");
        let cmd = engine.command();
        let vars: std::collections::HashMap<_, _> = cmd.get_envs().collect();
        assert_eq!(
            vars[std::ffi::OsStr::new("DOCKER_HOST")].unwrap(),
            "unix:///tmp/engine.sock"
        );
        assert!(vars[std::ffi::OsStr::new("DOCKER_CONTEXT")].is_none());
    }
}
