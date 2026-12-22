use crate::{containers::Launch, server, Project, State};
use anyhow::{ensure, Context, Result};
use std::{
    fs::{self, OpenOptions},
    io::{BufRead, BufReader},
    net::TcpListener,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::task::{JoinHandle, JoinSet};

const RELAY: &str = include_str!("relay.sh");

pub(crate) struct Gateway {
    relay: Child,
    listener: JoinHandle<()>,
}

impl Gateway {
    pub fn start(
        launch: &Launch,
        site: &Project,
        container: &str,
        log: &Path,
        shared: &Arc<Mutex<State>>,
    ) -> Result<Self> {
        let (tls, site_port, admin_port) = {
            let state = shared.lock().unwrap();
            (
                state.tls.clone().context("Local HTTPS requires TLS")?,
                state.port,
                state.admin_port,
            )
        };
        ensure!(
            site.port != 443 && site.port != site_port,
            "Container HTTPS port conflict"
        );
        // Each listener identifies one source. Only the site proxy is reachable through it.
        let socket = TcpListener::bind(("127.0.0.1", 0))?;
        let port = socket.local_addr()?.port();
        socket.set_nonblocking(true)?;
        let handle = tokio::runtime::Handle::try_current().context("HTTPS runtime unavailable")?;
        let listener = tokio::net::TcpListener::from_std(socket)?;
        let mut relay = launch.engine.command();
        relay.args([
            "run",
            "--rm",
            "-i",
            "--pull=never",
            "--read-only",
            "--tmpfs",
            "/tmp:rw,noexec,nosuid,nodev,size=1m",
            "--user",
            "65534:65534",
            "--cap-drop=ALL",
            "--security-opt=no-new-privileges",
            "--pids-limit",
            "12",
            "--memory",
            "24m",
            "--network",
            &format!("container:{container}"),
            "--label",
            &format!("io.branchquay.gateway={}", site.id),
            "--entrypoint",
            "/bin/sh",
            "nginx:stable-alpine",
            "-ec",
            RELAY,
            "relay",
            &port.to_string(),
            &site_port.to_string(),
        ]);
        let relay = relay
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(OpenOptions::new().append(true).create(true).open(log)?)
            .spawn()
            .context("Could not launch container HTTPS relay")?;
        let state = Arc::downgrade(shared);
        let source = site.id.clone();
        let listener = handle.spawn(async move {
            let mut connections = JoinSet::new();
            loop {
                tokio::select! {
                    result = listener.accept(), if connections.len() < 128 => {
                        let Ok((socket, peer)) = result else { break };
                        if !peer.ip().is_loopback() {continue;}
                        let Some(state) = state.upgrade() else { break };
                        connections.spawn(server::serve_https(socket, tls.acceptor(), state, admin_port, site_port, Some(source.clone())));
                    }
                    _ = connections.join_next(), if !connections.is_empty() => {}
                }
            }
        });
        let mut gateway = Self { relay, listener };
        let stdout = gateway
            .relay
            .stdout
            .take()
            .context("Missing relay output")?;
        let (send, recv) = mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(BufReader::new(stdout).lines().next());
        });
        ensure!(matches!(recv.recv_timeout(Duration::from_secs(12)), Ok(Some(Ok(line))) if line=="ready"),
            "Container HTTPS relay failed. Check host.docker.internal, available loopback ports and the local nginx:stable-alpine image.");
        Ok(gateway)
    }

    pub fn exited(&mut self) -> bool {
        self.listener.is_finished() || !matches!(self.relay.try_wait(), Ok(None))
    }
}

impl Drop for Gateway {
    fn drop(&mut self) {
        self.listener.abort();
        drop(self.relay.stdin.take());
        let deadline = Instant::now() + Duration::from_secs(3);
        while matches!(self.relay.try_wait(), Ok(None)) {
            if Instant::now() >= deadline {
                let _ = self.relay.kill();
                let _ = self.relay.wait();
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

pub(crate) fn prepare_trust(run: &mut Command, dir: &Path, ca: &[u8]) -> Result<()> {
    let trust = dir.join("trust");
    fs::create_dir(&trust)?;
    fs::write(
        trust.join("ca.pem"),
        pem::encode(&pem::Pem::new("CERTIFICATE", ca)),
    )?;
    fs::write(
        trust.join("branchquay.ini"),
        "curl.cainfo=/branchquay-trust/bundle.pem\nopenssl.cafile=/branchquay-trust/bundle.pem\n",
    )?;
    for value in [
        "NODE_EXTRA_CA_CERTS=/branchquay-trust/ca.pem",
        "SSL_CERT_FILE=/branchquay-trust/bundle.pem",
        "CURL_CA_BUNDLE=/branchquay-trust/bundle.pem",
        "REQUESTS_CA_BUNDLE=/branchquay-trust/bundle.pem",
        "PHP_INI_SCAN_DIR=:/branchquay-trust",
    ] {
        run.args(["--env", value]);
    }
    Ok(())
}

pub(crate) fn start_with_trust(launch: &Launch, id: &str, dir: &Path, log: &Path) -> Result<()> {
    // Preserve the image's trust roots and add only this profile's public certificate.
    let trust = dir.join("trust");
    let roots = dir.join("roots.crt");
    for source in [
        "/etc/ssl/certs/ca-certificates.crt",
        "/etc/pki/tls/certs/ca-bundle.crt",
        "/etc/ssl/cert.pem",
    ] {
        if launch
            .engine
            .command()
            .args(["cp", "-L", &format!("{id}:{source}")])
            .arg(&roots)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()?
            .success()
        {
            break;
        }
    }
    let mut bundle = Vec::new();
    if let Ok(meta) = roots.symlink_metadata() {
        ensure!(
            meta.is_file() && meta.len() <= 8 * 1024 * 1024,
            "Invalid image CA bundle"
        );
        bundle = fs::read(&roots)?;
        bundle.push(b'\n');
    }
    bundle.extend(fs::read(trust.join("ca.pem"))?);
    fs::write(trust.join("bundle.pem"), bundle)?;
    launch.execute(
        launch
            .engine
            .command()
            .arg("cp")
            .arg(&trust)
            .arg(format!("{id}:/branchquay-trust")),
        log,
        "Install public CA bundle",
    )?;
    launch.execute(
        launch.engine.command().args(["start", id]),
        log,
        "Docker start",
    )
}
