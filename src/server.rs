use crate::{tls::Certificates, State};
use anyhow::{ensure, Context, Result};
use http_body_util::{combinators::UnsyncBoxBody, BodyExt, Full, Limited};
use hyper::{
    body::{Bytes, Incoming},
    service::service_fn,
    Request, Response,
};
use hyper_util::rt::TokioIo;
use serde_json::json;
use std::{
    convert::Infallible,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::{TcpListener, TcpStream},
    sync::oneshot,
};

type Shared = Arc<Mutex<State>>;
type Reply = Response<UnsyncBoxBody<Bytes, hyper::Error>>;
fn reply(status: u16, mime: &str, data: impl Into<Bytes>) -> Reply {
    Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff")
        .header(
            "Content-Security-Policy",
            "default-src 'self'; frame-ancestors 'none'; object-src 'none'; base-uri 'none'",
        )
        .body(
            Full::new(data.into())
                .map_err(|never| match never {})
                .boxed_unsync(),
        )
        .unwrap()
}
async fn with<T: Send + 'static>(
    s: Shared,
    f: impl FnOnce(&mut State) -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(move || f(&mut s.lock().unwrap())).await?
}
async fn admin(req: Request<Incoming>, s: Shared, port: u16) -> Result<Reply> {
    let host = format!("127.0.0.1:{port}");
    ensure!(
        req.headers()
            .get("host")
            .is_some_and(|v| v == host.as_str()),
        "Invalid host"
    );
    if let Some(origin) = req.headers().get("origin") {
        ensure!(
            origin == format!("http://{host}").as_str(),
            "Invalid origin"
        );
    }
    if let Some(site) = req.headers().get("sec-fetch-site") {
        ensure!(
            site == "same-origin" || site == "none",
            "Cross-origin access denied"
        );
    }
    let path = req.uri().path().to_owned();
    let (op, input) = if req.method() == "GET" {
        match path.as_str() {
            "/" => {
                return Ok(reply(
                    200,
                    "text/html; charset=utf-8",
                    include_str!("../ui/index.html"),
                ))
            }
            "/app.js" => {
                return Ok(reply(
                    200,
                    "text/javascript; charset=utf-8",
                    include_str!("../ui/app.js"),
                ))
            }
            "/style.css" => return Ok(reply(200, "text/css", include_str!("../ui/style.css"))),
            "/icon.png" => {
                return Ok(reply(
                    200,
                    "image/png",
                    &include_bytes!("../desktop/icons/icon.png")[..],
                ))
            }
            "/services.js" => {
                return Ok(reply(
                    200,
                    "text/javascript; charset=utf-8",
                    include_str!("../ui/services.js"),
                ))
            }
            "/services.css" => {
                return Ok(reply(200, "text/css", include_str!("../ui/services.css")))
            }
            "/api/services" => ("services/list", json!({})),
            "/traffic.js" => {
                return Ok(reply(
                    200,
                    "text/javascript; charset=utf-8",
                    include_str!("../ui/traffic.js"),
                ))
            }
            "/inspector.js" => {
                return Ok(reply(
                    200,
                    "text/javascript; charset=utf-8",
                    include_str!("../ui/inspector.js"),
                ))
            }
            "/traffic.css" => return Ok(reply(200, "text/css", include_str!("../ui/traffic.css"))),
            "/inspector.css" => {
                return Ok(reply(200, "text/css", include_str!("../ui/inspector.css")))
            }
            _ if path.starts_with("/api/traffic/") => (
                "traffic",
                json!({"trace_id":path["/api/traffic/".len()..].parse::<u64>()?}),
            ),
            "/api/state" => ("state", json!({})),
            _ => (
                "logs",
                json!({"id":path.strip_prefix("/api/logs/").context("Unknown path")?}),
            ),
        }
    } else {
        ensure!(
            req.method() == "POST" && req.headers().get("X-BranchQuay").is_some_and(|v| v == "1"),
            "Missing request header"
        );
        let bytes = Limited::new(req.into_body(), 65536)
            .collect()
            .await
            .map_err(|_| anyhow::anyhow!("Invalid request body"))?
            .to_bytes();
        (
            path.strip_prefix("/api/").context("Unknown path")?,
            serde_json::from_slice(&bytes)?,
        )
    };
    if op == "choose" {
        let output = tokio::process::Command::new("/usr/bin/osascript")
            .args([
                "-e",
                "POSIX path of (choose folder with prompt \"BranchQuay\")",
            ])
            .output()
            .await?;
        let path = if output.status.success() {
            String::from_utf8(output.stdout)?.trim_end().to_owned()
        } else {
            String::new()
        };
        return Ok(reply(
            200,
            "application/json",
            json!({"path":path}).to_string(),
        ));
    }
    let op = op.to_owned();
    let result = tokio::task::spawn_blocking(move || dispatch(&s, &op, input)).await??;
    Ok(reply(200, "application/json", result.to_string()))
}
async fn proxy(mut req: Request<Incoming>, s: Shared, port: u16) -> Result<Reply> {
    let host = req
        .headers()
        .get("host")
        .context("Missing host")?
        .to_str()?
        .split(':')
        .next()
        .unwrap()
        .to_ascii_lowercase();
    let explicit = req
        .headers_mut()
        .remove("x-branchquay-source")
        .and_then(|v| v.to_str().ok().map(str::to_owned));
    let origin = ["origin", "referer"].iter().find_map(|name| {
        let uri = req
            .headers()
            .get(*name)?
            .to_str()
            .ok()?
            .parse::<hyper::Uri>()
            .ok()?;
        if uri.port_u16() != Some(port) {
            return None;
        }
        Some(uri.host()?.to_ascii_lowercase())
    });
    let browser = req.headers().contains_key("sec-fetch-mode");
    let (id, from, traffic) = with(s.clone(), move |st| {
        let id = st
            .projects
            .iter()
            .find(|p| p.worker_of.is_none() && p.domain == host)
            .context("Unknown site")?
            .id
            .clone();
        let source = st
            .projects
            .iter()
            .find(|p| explicit.as_ref() == Some(&p.id))
            .or_else(|| {
                st.projects.iter().find(|p| {
                    p.worker_of.is_none() && origin.as_ref() == Some(&p.domain) && p.id != id
                })
            });
        let from = source.map(|p| p.id.clone()).unwrap_or_else(|| {
            if browser {
                "Browser".into()
            } else {
                "Client".into()
            }
        });
        *st.hits.entry(id.clone()).or_default() += 1;
        Ok((id, from, st.traffic.clone()))
    })
    .await?;
    let trace = traffic.begin(from, id.clone(), &req);
    let upstream = with(s, move |st| {
        let p = st.project(&id)?;
        ensure!(p.runtime != "external" || p.port != 0, "No local port");
        let target = st.start(&id)?;
        ensure!(
            target != port && target != port - 1 && target > 0,
            "Invalid upstream port"
        );
        Ok((target, st.tls.is_some()))
    })
    .await;
    let (target, tls) = match upstream {
        Ok(values) => values,
        Err(error) => {
            trace.fail(502, "Service could not start");
            return Err(error);
        }
    };
    match forward(req, target, tls, &trace).await {
        Ok(response) => Ok(trace.response(response)),
        Err(error) => {
            trace.fail(502, "Upstream connection failed");
            Err(error)
        }
    }
}

async fn forward(
    mut req: Request<Incoming>,
    target: u16,
    tls: bool,
    trace: &crate::traffic::Trace,
) -> Result<Response<Incoming>> {
    let socket = tokio::time::timeout(Duration::from_secs(30), async {
        loop {
            if let Ok(sock) = TcpStream::connect(("127.0.0.1", target)).await {
                return sock;
            }
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
    })
    .await
    .context("Service did not open its port")?;
    let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(socket)).await?;
    tokio::spawn(async move {
        let _ = conn.with_upgrades().await;
    });
    let upgrade = req
        .headers()
        .contains_key("upgrade")
        .then(|| hyper::upgrade::on(&mut req));
    *req.uri_mut() = req
        .uri()
        .path_and_query()
        .context("Invalid path")?
        .as_str()
        .parse()?;
    req.headers_mut().insert(
        "x-forwarded-proto",
        if tls { "https" } else { "http" }.parse()?,
    );
    let mut response = tx
        .send_request(req.map(|body| trace.wrap_request(body)))
        .await?;
    let status = response.status().as_u16();
    if let Some(front) = upgrade.filter(|_| status == 101) {
        let back = hyper::upgrade::on(&mut response);
        tokio::spawn(async move {
            if let Ok((a, b)) = tokio::try_join!(front, back) {
                let _ =
                    tokio::io::copy_bidirectional(&mut TokioIo::new(a), &mut TokioIo::new(b)).await;
            }
        });
    }
    Ok(response)
}
async fn handle<T: AsyncRead + AsyncWrite + Unpin + Send + 'static>(
    socket: T,
    s: Shared,
    port: u16,
    control: bool,
) {
    let handler = service_fn(move |req| {
        let state = s.clone();
        async move {
            let result = if control {
                admin(req, state, port).await
            } else {
                proxy(req, state, port).await
            };
            Ok::<_, Infallible>(result.unwrap_or_else(|e| {
                if control {
                    reply(
                        400,
                        "application/json",
                        json!({"error":e.to_string()}).to_string(),
                    )
                } else {
                    reply(
                        502,
                        "text/plain",
                        "Site unavailable. Check trust, runtime and logs in BranchQuay.",
                    )
                }
            }))
        }
    });
    let _ = hyper::server::conn::http1::Builder::new()
        .serve_connection(TokioIo::new(socket), handler)
        .with_upgrades()
        .await;
}
fn scan_signature(st: &mut State) -> (Vec<String>, Vec<(String, Option<u16>)>) {
    let projects = st.projects.iter().map(|p| p.fingerprint()).collect();
    let ids: Vec<_> = st.projects.iter().map(|p| p.id.clone()).collect();
    let running = ids
        .into_iter()
        .map(|id| {
            let port = st.manager.port(&id);
            (id, port)
        })
        .collect();
    (projects, running)
}

pub async fn serve(port: u16, https: bool, shutdown: oneshot::Receiver<()>) -> Result<()> {
    serve_ready(port, https, shutdown, std::sync::mpsc::channel().0).await
}
pub async fn serve_ready(
    port: u16,
    https: bool,
    shutdown: oneshot::Receiver<()>,
    ready: std::sync::mpsc::Sender<()>,
) -> Result<()> {
    serve_inner(port, https, shutdown, Some(ready), None).await
}

fn dispatch(shared: &Shared, op: &str, input: serde_json::Value) -> Result<serde_json::Value> {
    if let Some(action) = op.strip_prefix("services/") {
        let (services, changes) = {
            let state = shared.lock().unwrap();
            (state.services.clone(), state.changes.clone())
        };
        let result = services.handle(action, input);
        if !matches!(action, "list" | "credentials" | "logs") {
            changes.send_modify(|n| *n = n.wrapping_add(1));
        }
        return result;
    }
    let mut state = shared.lock().unwrap();
    let result = state.action(op, input);
    if !matches!(op, "state" | "traffic" | "logs") {
        state.changes.send_modify(|n| *n = n.wrapping_add(1));
    }
    result
}

#[derive(Clone)]
pub struct Desktop {
    shared: Shared,
    changes: tokio::sync::watch::Sender<u64>,
}
impl Desktop {
    pub fn set_history_limit(&self, limit: usize) {
        self.shared.lock().unwrap().traffic.set_limit(limit);
    }

    pub fn overview(&self) -> serde_json::Value {
        let mut state = self.shared.lock().unwrap();
        let projects = state.project_list(false);
        json!({"projects":projects,"roots":state.config.roots,"idle_minutes":state.config.idle_minutes,"https":state.tls.is_some()})
    }
    pub fn request(&self, op: &str, input: serde_json::Value) -> Result<serde_json::Value> {
        dispatch(&self.shared, op, input)
    }
    pub fn subscribe(&self) -> tokio::sync::watch::Receiver<u64> {
        self.changes.subscribe()
    }
}

pub async fn serve_desktop(
    port: u16,
    https: bool,
    shutdown: oneshot::Receiver<()>,
    ready: std::sync::mpsc::Sender<Desktop>,
) -> Result<()> {
    serve_inner(port, https, shutdown, None, Some(ready)).await
}

async fn serve_inner(
    port: u16,
    https: bool,
    mut shutdown: oneshot::Receiver<()>,
    ready: Option<std::sync::mpsc::Sender<()>>,
    desktop_ready: Option<std::sync::mpsc::Sender<Desktop>>,
) -> Result<()> {
    ensure!(port > 0 && port < u16::MAX, "Invalid port");
    let admin = TcpListener::bind(("127.0.0.1", port)).await?;
    let sites = TcpListener::bind(("127.0.0.1", port + 1)).await?;
    let dir = crate::home()?;
    let tls = if https {
        Some(Certificates::open(&dir)?)
    } else {
        None
    };
    let shared = Arc::new(Mutex::new(State::open(dir, port + 1, tls.clone())?));
    let services = shared.lock().unwrap().services.clone();
    tokio::task::spawn_blocking(move || services.reopen());
    let (stop, stopped) = oneshot::channel();
    let monitor = tokio::spawn(crate::monitor::run(shared.clone(), stopped));
    let changes = shared.lock().unwrap().changes.clone();
    if let Some(ready) = ready {
        let _ = ready.send(());
    }
    if let Some(ready) = desktop_ready {
        let _ = ready.send(Desktop {
            shared: shared.clone(),
            changes: changes.clone(),
        });
    }
    let mut timer = tokio::time::interval(Duration::from_secs(15));
    timer.tick().await;
    loop {
        tokio::select! {
            _ = &mut shutdown => break,
            socket = admin.accept() => {
                tokio::spawn(handle(socket?.0,shared.clone(),port,true));
            }
            socket = sites.accept() => {
                let socket=socket?.0;
                let state=shared.clone();
                let acceptor=tls.as_ref().map(|t|t.acceptor());
                tokio::spawn(async move {
                    if let Some(a)=acceptor {
                        if let Ok(stream)=a.accept(socket).await {
                            handle(stream,state,port+1,false).await;
                        }
                    } else {
                        handle(socket,state,port+1,false).await;
                    }
                });
            }
            _ = timer.tick() => {
                let state=shared.clone();
                tokio::task::spawn_blocking(move|| {
                    if let Ok(mut st)=state.try_lock() {
                        let before = scan_signature(&mut st);
                        st.idle();
                        let cfg=st.config.clone();
                        if let Err(err)=st.refresh(cfg) {
                            eprintln!("Scan: {err}");
                        }
                        if before != scan_signature(&mut st) { st.changes.send_modify(|n| *n = n.wrapping_add(1)); }
                    }
                });
            }
        }
    }
    let _ = stop.send(());
    monitor.await?;
    with(shared, |st| {
        drop(std::mem::take(&mut st.manager));
        Ok(())
    })
    .await
}

#[cfg(test)]
mod desktop_tests {
    use super::*;

    #[test]
    fn project_overview_ignores_traffic_and_request_counters() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut state = State::open(dir.path().into(), 47100, None)?;
        state.projects.push(crate::Project {
            id: "test".into(),
            name: "Sample".into(),
            ..Default::default()
        });
        state.hits.insert("test".into(), 7);
        let desktop = Desktop {
            changes: state.changes.clone(),
            shared: Arc::new(Mutex::new(state)),
        };
        let overview = desktop.overview();
        let full = desktop.request("state", json!({}))?;
        assert!(overview.get("events").is_none());
        assert!(overview["projects"][0].get("requests").is_none());
        assert_eq!(full["projects"][0]["requests"], 7);
        assert_eq!(overview["projects"][0]["name"], "Sample");
        assert_eq!(overview["roots"], full["roots"]);
        assert_eq!(overview["https"], full["https"]);
        Ok(())
    }

    #[test]
    fn desktop_requests_share_state_and_signal_mutations() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let shared = Arc::new(Mutex::new(State::open(dir.path().into(), 47100, None)?));
        let changes = shared.lock().unwrap().changes.clone();
        let desktop = Desktop { shared, changes };
        let mut receiver = desktop.subscribe();
        assert_eq!(desktop.request("state", json!({}))?["capture"], false);
        assert!(!receiver.has_changed()?);
        desktop.request("capture", json!({"enabled":true}))?;
        assert!(receiver.has_changed()?);
        receiver.borrow_and_update();
        assert_eq!(desktop.request("state", json!({}))?["capture"], true);
        assert!(desktop.request("unknown", json!({})).is_err());
        assert!(desktop.request("services/list", json!({})).is_ok());
        Ok(())
    }
    #[tokio::test]
    async fn http_and_desktop_share_dispatch_and_invalidation() -> Result<()> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let dir = tempfile::tempdir()?;
        let shared = Arc::new(Mutex::new(State::open(dir.path().into(), 47100, None)?));
        let changes = shared.lock().unwrap().changes.clone();
        let desktop = Desktop {
            shared: shared.clone(),
            changes,
        };
        let mut receiver = desktop.subscribe();
        assert!(desktop
            .request("services/credentials", json!({"id":"missing"}))
            .is_err());
        assert!(!receiver.has_changed()?);
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let task = tokio::spawn(async move {
            let (socket, _) = listener.accept().await.unwrap();
            handle(socket, shared, port, true).await;
        });
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await?;
        let body = r#"{"enabled":true}"#;
        let request = format!("POST /api/capture HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-BranchQuay: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        stream.write_all(request.as_bytes()).await?;
        let mut response = String::new();
        stream.read_to_string(&mut response).await?;
        task.await?;
        assert!(response.starts_with("HTTP/1.1 200"));
        assert!(receiver.has_changed()?);
        receiver.borrow_and_update();
        assert_eq!(desktop.request("state", json!({}))?["capture"], true);
        assert!(!receiver.has_changed()?);
        Ok(())
    }
}
