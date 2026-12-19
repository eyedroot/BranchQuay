use crate::{
    sockets::{Endpoint, Tracker},
    State,
};
use anyhow::{ensure, Context, Result};
use serde_json::json;
use std::{
    collections::BTreeMap,
    process::Stdio,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdout, Command},
    sync::oneshot,
    time::timeout,
};

const MAX_PROBES: usize = 24;
const MAX_SAMPLE: u64 = 512 * 1024;
pub type Scopes = Vec<(String, String, String)>;

async fn docker(args: &[&str]) -> Result<String> {
    let output = timeout(
        Duration::from_secs(5),
        Command::new("docker")
            .args(args)
            .kill_on_drop(true)
            .output(),
    )
    .await??;
    ensure!(output.status.success(), "Docker inspection failed");
    Ok(String::from_utf8(output.stdout)?)
}

// Docker can keep a container ID across restarts while replacing its network namespace.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct ProbeKey {
    container: String,
    sandbox: String,
}

async fn inventory(scopes: &Scopes) -> Result<(BTreeMap<ProbeKey, Endpoint>, bool)> {
    let mut owners = BTreeMap::new();
    let mut partial = false;
    for (id, kind, key) in scopes {
        let selector = match kind.as_str() {
            "compose" => format!("label=com.docker.compose.project={key}"),
            "instance" => format!("label=io.branchquay.instance={key}"),
            "docker" => format!("name=^/{key}$"),
            "supabase" => format!("label=com.supabase.cli.project={key}"),
            _ => continue,
        };
        let result = docker(&[
            "ps",
            "--no-trunc",
            "--filter",
            &selector,
            "--format",
            "{{.ID}}",
        ])
        .await?;
        if result.trim().is_empty() {
            partial = true;
        }
        for cid in result.lines() {
            if owners.len() >= MAX_PROBES {
                partial = true;
                break;
            }
            owners.insert(cid.to_owned(), id);
        }
    }
    let mut map = BTreeMap::new();
    if owners.is_empty() {
        return Ok((map, partial));
    }
    let mut args = vec![
        "inspect",
        "--type",
        "container",
        "--format",
        r#"{{.Id}} {{.NetworkSettings.SandboxID}} {{.Name}} {{.HostConfig.NetworkMode}} {{index .Config.Labels "com.docker.compose.service"}} {{range .NetworkSettings.Networks}}{{.IPAddress}} {{.GlobalIPv6Address}} {{end}}"#,
    ];
    args.extend(owners.keys().map(String::as_str));
    for line in docker(&args).await?.lines() {
        let mut fields = line.split(' ');
        let Some(cid) = fields.next() else { continue };
        let Some(project) = owners.get(cid) else {
            continue;
        };
        let sandbox = fields.next().unwrap_or("");
        let name = fields.next().unwrap_or("").trim_start_matches('/');
        let mode = fields.next().unwrap_or("");
        let service = fields.next().unwrap_or("");
        let ips: Vec<_> = fields.filter_map(|ip| ip.parse().ok()).collect();
        if sandbox.is_empty()
            || matches!(mode, "host" | "none" | "")
            || mode.starts_with("container:")
            || ips.is_empty()
        {
            partial = true;
            continue;
        }
        let name = if name.starts_with("branchquay-svc-") {
            project.as_str()
        } else if service.is_empty() || service == "<no" {
            name
        } else {
            service
        };
        map.insert(
            ProbeKey {
                container: cid.to_owned(),
                sandbox: sandbox.into(),
            },
            Endpoint {
                id: format!("container:{}", &cid[..12]),
                name: name.into(),
                project: project.to_string(),
                ips,
            },
        );
    }
    Ok((map, partial))
}

struct Probe {
    child: Child,
    out: BufReader<ChildStdout>,
}
impl Probe {
    fn spawn(cid: &str) -> Result<Self> {
        // EOF on stdin ends the helper when the desktop app exits, including an unexpected disconnect.
        let script = "while read -r -t 60 tick; do cat /proc/net/tcp || exit 1; if test -r /proc/net/tcp6; then cat /proc/net/tcp6; fi; echo END; done";
        let mut child = Command::new("docker")
            .args([
                "run",
                "--rm",
                "-i",
                "--pull=never",
                "--label",
                "io.branchquay.observer=1",
                "--read-only",
                "--cap-drop=ALL",
                "--security-opt=no-new-privileges",
                "--user",
                "65534:65534",
                "--pids-limit",
                "8",
                "--memory",
                "12m",
                "--network",
                &format!("container:{cid}"),
                "--entrypoint",
                "/bin/sh",
                "busybox:latest",
                "-c",
                script,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let out = BufReader::new(child.stdout.take().context("Observer stdout")?);
        Ok(Self { child, out })
    }
    async fn read(&mut self) -> Result<String> {
        self.child
            .stdin
            .as_mut()
            .context("Observer stopped")?
            .write_all(b"sample\n")
            .await?;
        let mut sample = String::new();
        let mut reader = (&mut self.out).take(MAX_SAMPLE);
        loop {
            let offset = sample.len();
            ensure!(
                reader.read_line(&mut sample).await? > 0,
                "Observer disconnected or sample too large"
            );
            if &sample[offset..] == "END\n" {
                break;
            }
        }
        Ok(sample)
    }
    async fn stop(mut self) {
        drop(self.child.stdin.take());
        let _ = timeout(Duration::from_secs(3), self.child.wait()).await;
    }
}
#[derive(Default)]
struct Monitor {
    scopes: Scopes,
    endpoints: BTreeMap<ProbeKey, Endpoint>,
    probes: BTreeMap<ProbeKey, Probe>,
    tracker: Tracker,
    next_scan: Option<Instant>,
    partial: bool,
}
impl Monitor {
    async fn reconcile(&mut self, scopes: Scopes) -> Result<()> {
        if self.scopes == scopes && self.next_scan.is_some_and(|t| t > Instant::now()) {
            return Ok(());
        }
        let (endpoints, partial) = inventory(&scopes).await?;
        self.scopes = scopes;
        self.partial = partial;
        self.endpoints = endpoints;
        for (id, probe) in std::mem::take(&mut self.probes) {
            if self.endpoints.contains_key(&id) {
                self.probes.insert(id, probe);
            } else {
                probe.stop().await;
            }
        }
        for id in self.endpoints.keys() {
            if !self.probes.contains_key(id) {
                self.probes.insert(id.clone(), Probe::spawn(&id.container)?);
            }
        }
        self.next_scan = Some(Instant::now() + Duration::from_secs(12));
        Ok(())
    }
    async fn stop(&mut self) {
        for (_, probe) in std::mem::take(&mut self.probes) {
            probe.stop().await
        }
        *self = Self::default();
    }
    async fn sample(&mut self, scopes: Scopes, shared: &Arc<Mutex<State>>) -> Result<()> {
        self.reconcile(scopes.clone()).await?;
        let mut samples = Vec::new();
        for (id, probe) in &mut self.probes {
            let text = timeout(Duration::from_secs(6), probe.read()).await??;
            samples.push((self.endpoints[id].clone(), text));
        }
        let events = self.tracker.observe(&samples);
        let mut state = shared.lock().unwrap();
        if state.scopes() != scopes {
            return Ok(());
        }
        let status = if samples.is_empty() {
            "unavailable"
        } else if self.partial {
            "partial"
        } else {
            "active"
        };
        let tracking = json!({"status":status,"message":""});
        if state.tracking != tracking || !state.containers.iter().eq(self.endpoints.values()) {
            state.tracking = tracking;
            state.containers = self.endpoints.values().cloned().collect();
            state.changes.send_modify(|n| *n = n.wrapping_add(1));
        }
        for conn in events {
            for project in [&conn.from.project, &conn.to.project] {
                if let Some(last) = state.used.get_mut(project) {
                    *last = Instant::now();
                }
            }
            state.traffic.connection(conn);
        }
        Ok(())
    }
}
pub async fn run(shared: Arc<Mutex<State>>, mut shutdown: oneshot::Receiver<()>) {
    let mut monitor = Monitor::default();
    let mut delay = Duration::from_secs(1);
    loop {
        tokio::select! {
            _ = &mut shutdown => break,
            _ = tokio::time::sleep(delay) => {}
        }
        delay = Duration::from_secs(1);
        let scopes = match shared.try_lock() {
            Ok(state) => {
                // A stop and restart can both finish between two TCP samples.
                if state.services.take_scope_change() {
                    monitor.next_scan = None;
                }
                state.scopes()
            }
            Err(_) => continue,
        };
        if scopes.is_empty() {
            if !monitor.scopes.is_empty() {
                monitor.stop().await;
                let mut state = shared.lock().unwrap();
                state.containers.clear();
                state.tracking = json!({"status":"starting","message":""});
                state.changes.send_modify(|n| *n = n.wrapping_add(1));
            }
            continue;
        }
        if monitor.sample(scopes, &shared).await.is_err() {
            monitor.stop().await;
            let mut st = shared.lock().unwrap();
            let before = json!([st.tracking, st.containers]);
            st.tracking = json!({"status":"unavailable","message":"Check Docker and the local busybox:latest image."});
            st.containers.clear();
            if before != json!([st.tracking, st.containers]) {
                st.changes.send_modify(|n| *n = n.wrapping_add(1));
            }
            delay = Duration::from_secs(12);
        }
    }
    monitor.stop().await;
}
