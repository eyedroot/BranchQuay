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
pub(super) type Reply = Response<UnsyncBoxBody<Bytes, hyper::Error>>;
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
            "/api/services" => ("services/list", json!({"details":true})),
            "/api/engine" => ("engine", json!({})),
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
        if path == "/v1/traces" {
            ensure!(
                req.headers()
                    .get("content-type")
                    .and_then(|v| v.to_str().ok())
                    .is_some_and(|v| v
                        .split(';')
                        .next()
                        .is_some_and(|v| v.trim().eq_ignore_ascii_case("application/json")))
                    && !req.headers().contains_key("content-encoding"),
                "Expected uncompressed OTLP JSON"
            );
        }
        let bytes = Limited::new(req.into_body(), 65536)
            .collect()
            .await
            .map_err(|_| anyhow::anyhow!("Invalid request body"))?
            .to_bytes();
        if path == "/v1/traces" {
            let batch = serde_json::from_slice(&bytes)?;
            let response = with(s, move |state| {
                let traces = state.traces.as_mut().context("OTLP collection disabled")?;
                let response = traces.accept(&batch)?;
                state.trace_revision = state.trace_revision.wrapping_add(1);
                state.changes.send_modify(|n| *n = n.wrapping_add(1));
                Ok(response)
            })
            .await?;
            return Ok(reply(200, "application/json", response.to_string()));
        }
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
fn effective_port(uri: &hyper::Uri) -> Option<u16> {
    uri.port_u16().or_else(|| match uri.scheme_str() {
        Some("https") => Some(443),
        Some("http") => Some(80),
        _ => None,
    })
}

fn request_authority(headers: &hyper::HeaderMap) -> Result<String> {
    let authority = headers.get("host").context("Missing host")?.to_str()?;
    ensure!(
        authority.len() <= 253
            && !authority.is_empty()
            && authority
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b':')),
        "Invalid host"
    );
    if let Some((_, port)) = authority.split_once(':') {
        ensure!(
            !port.is_empty()
                && port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|p| p > 0),
            "Invalid host port"
        );
    }
    let parsed: hyper::http::uri::Authority = authority.parse()?;
    ensure!(
        !parsed.host().is_empty()
            && !parsed.host().starts_with('.')
            && !parsed.host().ends_with('.'),
        "Invalid host"
    );
    Ok(authority.to_ascii_lowercase())
}

async fn proxy(
    mut req: Request<Incoming>,
    s: Shared,
    port: u16,
    admin_port: u16,
    relay: Option<(String, String)>,
) -> Result<Reply> {
    let request_host = request_authority(req.headers())?;
    let host = request_host
        .split_once(':')
        .map_or(request_host.as_str(), |(domain, _)| domain)
        .to_owned();
    let mismatched_host = relay.as_ref().is_some_and(|(_, sni)| {
        &host != sni
            || !(request_host == host
                || request_host == format!("{host}:{port}")
                || request_host == format!("{host}:443"))
    });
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
        if effective_port(&uri) != Some(port) {
            return None;
        }
        Some(uri.host()?.to_ascii_lowercase())
    });
    let browser = req.headers().contains_key("sec-fetch-mode");
    let document = crate::openapi::candidate(&req);
    let (route, from, traffic, document, https) = with(s.clone(), move |st| {
        let project = st
            .projects
            .iter()
            .find(|p| p.worker_of.is_none() && p.domain == host);
        let route = project.map(|p| {
            (
                p.id.clone(),
                st.receiver(&p.id).to_owned(),
                !p.route_candidates.is_empty(),
            )
        });
        let document = project.and_then(|p| {
            document.then(|| crate::site_address::authority(&p.domain, port, st.tls.is_some()))
        });
        let https = st.tls.is_some();
        let source = st
            .projects
            .iter()
            .find(|p| explicit.as_ref() == Some(&p.id))
            .map(|p| p.id.clone())
            .or_else(|| {
                let source = st
                    .projects
                    .iter()
                    .find(|p| p.worker_of.is_none() && origin.as_ref() == Some(&p.domain))?;
                let receiver = st.receiver(&source.id);
                (route.as_ref().is_none_or(|(_, id, _)| id != receiver))
                    .then(|| receiver.to_owned())
            });
        let from = if let Some((source, _)) = relay {
            let caller = st.project(&source)?;
            ensure!(
                caller.local_https && st.trusted(&caller) && st.manager.port(&source).is_some(),
                "Inactive source"
            );
            st.used.insert(source.clone(), std::time::Instant::now());
            source
        } else {
            source.unwrap_or_else(|| {
                if browser {
                    "Browser".into()
                } else {
                    "Client".into()
                }
            })
        };
        if let Some((_, id, _)) = &route {
            *st.hits.entry(id.clone()).or_default() += 1;
        }
        Ok((route, from, st.traffic.clone(), document, https))
    })
    .await?;
    let Some((owner, id, switchable)) = route else {
        let target = format!("unrouted:{request_host}");
        traffic
            .begin(from, target, &req, request_host, https)
            .proxy_fail("unknown_site", "Unknown site");
        anyhow::bail!("Unknown site");
    };
    let trace = traffic.begin(from, id.clone(), &req, request_host, https);
    if mismatched_host {
        trace.proxy_fail(
            "tls_name_mismatch",
            "Container request does not match the TLS destination",
        );
        anyhow::bail!("Container TLS host mismatch");
    }
    let revalidate =
        switchable && matches!(*req.method(), hyper::Method::GET | hyper::Method::HEAD);
    let switched_read = revalidate && owner != id;
    let upstream = tokio::task::spawn_blocking(move || {
        {
            let st = s.lock().unwrap();
            let p = st.project(&id)?;
            ensure!(p.runtime != "external" || p.port != 0, "No local port");
        }
        let target = start_receiver(&s, &owner, &id)?;
        ensure!(
            target != port && target != admin_port && target > 0,
            "Invalid upstream port"
        );
        Ok(target)
    })
    .await?;
    let target = match upstream {
        Ok(target) => target,
        Err(error) => {
            trace.proxy_fail("start_failed", "Service could not start");
            return Err(error);
        }
    };
    if document.is_some() {
        crate::openapi::prepare(req.headers_mut());
    } else if switched_read {
        // Two checkouts can share modification times or ETags while serving different files.
        req.headers_mut().remove(hyper::header::IF_NONE_MATCH);
        req.headers_mut().remove(hyper::header::IF_MODIFIED_SINCE);
    }
    match forward(req, target, https, &trace).await {
        Ok(mut response) => {
            if revalidate {
                // Even before the first switch, the browser must check which checkout is current.
                response.headers_mut().append(
                    hyper::header::CACHE_CONTROL,
                    hyper::header::HeaderValue::from_static(if switched_read {
                        "no-store"
                    } else {
                        "no-cache"
                    }),
                );
            }
            match document {
                Some(authority) => {
                    crate::openapi::respond(response, trace, &authority, https).await
                }
                None => Ok(trace.response(response)),
            }
        }
        Err(error) => {
            trace.proxy_fail("upstream_unreachable", "Upstream connection failed");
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
    admin_port: u16,
    site_port: Option<u16>,
    relay: Option<(String, String)>,
) {
    let handler = service_fn(move |req| {
        let state = s.clone();
        let relay = relay.clone();
        async move {
            let result = match site_port {
                Some(port) => proxy(req, state, port, admin_port, relay).await,
                None => admin(req, state, admin_port).await,
            };
            Ok::<_, Infallible>(result.unwrap_or_else(|e| {
                if site_port.is_none() {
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

pub(super) fn start(shared: &Shared, id: &str) -> Result<u16> {
    start_receiver(shared, id, id)
}

fn start_receiver(shared: &Shared, owner: &str, id: &str) -> Result<u16> {
    let gate = {
        let mut st = shared.lock().unwrap();
        st.check_receiver(owner, id)?;
        if let Some(port) = st.ready_port(id)? {
            return Ok(port);
        }
        st.launch_lock.clone()
    };
    // Only cold starts queue. A build must not hold the state lock needed by active requests.
    let _guard = gate.lock().unwrap();
    shared.lock().unwrap().check_receiver(owner, id)?;
    let port = start_locked(shared, id)?;
    if id != owner {
        shared.lock().unwrap().check_receiver(owner, id)?;
    }
    Ok(port)
}

fn start_locked(shared: &Shared, id: &str) -> Result<u16> {
    let (plan, engine, closing, https, port, ca) = {
        let mut st = shared.lock().unwrap();
        if let Some(port) = st.ready_port(id)? {
            return Ok(port);
        }
        let plan = st.plan(id)?;
        ensure!(
            !st.closing.load(std::sync::atomic::Ordering::Relaxed),
            "Engine is shutting down"
        );
        for p in &plan {
            ensure!(
                p.definition == crate::discover::definition_digest(p),
                "Launch definition changed. Refresh and review the project."
            );
        }
        for p in &plan {
            st.manager.clear_exited(&p.id)?;
        }
        for p in &plan {
            st.starting.insert(p.id.clone());
            st.failures.remove(&p.id);
            st.failed_logs.remove(&p.id);
        }
        st.changes.send_modify(|n| *n = n.wrapping_add(1));
        (
            plan,
            st.engine.current.clone(),
            st.closing.clone(),
            st.tls.is_some(),
            st.port,
            st.tls.as_ref().map(|_| st.dir.join("ca.pem")),
        )
    };
    let mut pending = crate::runtime::Manager::default();
    let mut current = id;
    let result = (|| {
        let mut target = 0;
        for p in &plan {
            current = &p.id;
            let existing = shared.lock().unwrap().manager.port(&p.id);
            if let Some(port) = existing {
                target = port;
                continue;
            }
            let url = crate::site_address::origin(&p.domain, port, https);
            let (env, gateway_ca) = {
                let st = shared.lock().unwrap();
                let ca = if p.local_https {
                    ensure!(
                        matches!(
                            p.runtime.as_str(),
                            "docker" | "docker-php" | "docker-php-mix"
                        ) && p.port != 443
                            && p.port != port,
                        "Local HTTPS requires a Docker site without a conflicting HTTPS port"
                    );
                    Some(
                        st.tls
                            .as_ref()
                            .context("Local HTTPS requires TLS")?
                            .info()?
                            .ca_der,
                    )
                } else {
                    None
                };
                (st.connection_env(p)?, ca)
            };
            let launch = crate::containers::Launch {
                env,
                gateway_ca,
                engine: &engine,
                closing: &closing,
                url: &url,
                ca: ca.as_deref(),
            };
            target = pending.start(p, &launch)?;
            if p.local_https {
                pending.route(p, &launch, shared)?;
            }
            pending.wait_ready(p, &closing)?;
        }
        let mut st = shared.lock().unwrap();
        ensure!(
            !closing.load(std::sync::atomic::Ordering::Relaxed),
            "Engine is shutting down"
        );
        for p in &plan {
            ensure!(
                st.trusted(p) && st.project(&p.id)?.fingerprint() == p.fingerprint(),
                "Project changed during startup. Review it again."
            );
        }
        st.manager.adopt(&mut pending);
        for p in &plan {
            st.used.insert(p.id.clone(), std::time::Instant::now());
        }
        Ok(target)
    })();
    let log = if result.is_err() {
        pending.logs(current)
    } else {
        String::new()
    };
    let mut st = shared.lock().unwrap();
    if !log.is_empty() {
        st.failed_logs.insert(current.to_owned(), log);
    }
    for p in &plan {
        st.starting.remove(&p.id);
    }
    if let Err(err) = &result {
        let message = format!("{err:#}");
        if st.projects.iter().any(|p| p.id == current) {
            st.failures.insert(current.to_owned(), message.clone());
        }
        if st.projects.iter().any(|p| p.id == id) {
            st.failures.insert(id.into(), message);
        }
    }
    st.changes.send_modify(|n| *n = n.wrapping_add(1));
    result
}

fn stop(shared: &Shared, op: &str, input: serde_json::Value) -> Result<serde_json::Value> {
    let gate = shared.lock().unwrap().launch_lock.clone();
    let _guard = gate.lock().unwrap();
    stop_locked(shared, op, input)
}

fn stop_locked(shared: &Shared, op: &str, input: serde_json::Value) -> Result<serde_json::Value> {
    let id = input["id"].as_str().context("Missing project")?.to_owned();
    let mut pending = {
        let mut state = shared.lock().unwrap();
        let p = state.project(&id)?;
        ensure!(!state.busy(&id), "Stop dependent services first");
        // Supabase ownership can transfer to another entry in the same manager.
        let detached = if p.runtime == "supabase" {
            None
        } else {
            state.manager.detach(&id)
        };
        state.changes.send_modify(|n| *n = n.wrapping_add(1));
        let Some(pending) = detached else {
            return state.action(op, input);
        };
        state.stopping = Some(id.clone());
        pending
    };
    let result = pending.stop(&id);
    let mut st = shared.lock().unwrap();
    st.stopping = None;
    st.changes.send_modify(|n| *n = n.wrapping_add(1));
    if let Err(e) = result {
        st.manager.adopt(&mut pending);
        return Err(e);
    }
    st.used.remove(&id);
    if op == "revoke" && st.projects.iter().any(|p| p.id == id) {
        return st.action(op, input);
    }
    Ok(json!({}))
}

fn switch_worktree(shared: &Shared, input: &serde_json::Value) -> Result<serde_json::Value> {
    let owner = input["id"].as_str().context("Missing original site")?;
    let previous = input["previous"]
        .as_str()
        .context("Missing current receiver")?;
    let target = match input.get("target") {
        Some(serde_json::Value::Null) => owner,
        Some(serde_json::Value::String(id)) if id != owner => id,
        _ => anyhow::bail!("Select a worktree or restore the original site"),
    };
    let gate = shared.lock().unwrap().launch_lock.clone();
    let _guard = gate.lock().unwrap();
    let (running, already_started) = {
        let mut st = shared.lock().unwrap();
        (
            st.check_switch(owner, previous, target)?,
            st.manager.port(target).is_some(),
        )
    };
    // Keep serving the old route while the replacement binds its port. An idle route stays idle.
    if running {
        start_locked(shared, target)?;
    }
    let switch = (|| -> Result<()> {
        {
            let mut st = shared.lock().unwrap();
            let still_running = st.check_switch(owner, previous, target)?;
            ensure!(
                running == still_running,
                "Previous receiver changed. Check the current selection."
            );
            ensure!(
                !running || st.manager.port(target).is_some(),
                "The new receiver stopped during startup"
            );
            st.save_route(owner, target)?;
        }
        if running {
            if let Err(error) = stop_locked(shared, "stop", json!({"id":previous})) {
                shared.lock().unwrap().save_route(owner, previous)?;
                return Err(error);
            }
        }
        Ok(())
    })();
    if switch.is_err() && running && !already_started {
        stop_locked(shared, "stop", json!({"id":target}))?;
    }
    switch?;
    Ok(json!({"id":owner, "receiver":target}))
}

fn dispatch(shared: &Shared, op: &str, input: serde_json::Value) -> Result<serde_json::Value> {
    if op == "worktree-route" {
        return switch_worktree(shared, &input);
    }
    if matches!(op, "stop" | "revoke") {
        return stop(shared, op, input);
    }
    if op == "start" {
        return Ok(json!({"port":start(shared,input["id"].as_str().context("Missing project")?)?}));
    }
    if op == "engine" {
        let (current, mut info) = {
            let state = shared.lock().unwrap();
            (state.engine.current.clone(), state.engine.describe())
        };
        let limits = current.limits();
        info["connected"] = json!(limits.is_some());
        info["limits"] = json!(limits);
        return Ok(info);
    }
    if op == "engine/select" {
        let id = input["id"].as_str().context("Missing engine")?;
        let choice = (id != "auto").then(|| id.to_owned());
        let catalog = crate::engine::Catalog::discover(choice.as_deref());
        let services = {
            let mut state = shared.lock().unwrap();
            state.select_engine(choice, catalog)?;
            state.changes.send_modify(|n| *n = n.wrapping_add(1));
            state.services.clone()
        };
        services.reopen();
        return Ok(json!({}));
    }
    if op == "engine/start" {
        let (engine, services, closing) = {
            let state = shared.lock().unwrap();
            (
                state.engine.current.clone(),
                state.services.clone(),
                state.closing.clone(),
            )
        };
        engine.start(&input, &closing)?;
        services.reopen();
        shared
            .lock()
            .unwrap()
            .changes
            .send_modify(|n| *n = n.wrapping_add(1));
        return Ok(json!({}));
    }
    if let Some(action) = op.strip_prefix("services/") {
        let (services, changes, engine) = {
            let state = shared.lock().unwrap();
            (
                state.services.clone(),
                state.changes.clone(),
                (action == "list").then(|| (state.engine.describe(), state.engine.current.clone())),
            )
        };
        let details = input["details"] == true;
        let mut result = services.handle(action, input);
        if let (Some((mut engine, current)), Ok(data)) = (engine, &mut result) {
            if details {
                if data["docker"] == true {
                    engine["limits"] = json!(current.limits());
                }
                let fresh = crate::engine::Catalog::discover(Some(&current.id));
                engine["options"] = fresh.describe()["options"].take();
            }
            data["engine"] = engine;
        }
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
    /// Returns the public chain of the active HTTPS listener, or an error in HTTP mode.
    pub fn certificate(&self) -> Result<crate::CertificateInfo> {
        let state = self.shared.lock().unwrap();
        state
            .tls
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("HTTPS is disabled"))?
            .info()
    }

    /// Replaces the certificate for future connections while preserving the CA and active sessions.
    pub fn renew_certificate(&self) -> Result<crate::CertificateInfo> {
        let state = self.shared.lock().unwrap();
        let tls = state
            .tls
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("HTTPS is disabled"))?;
        tls.update(&state.projects)?;
        tls.info()
    }
    pub fn snapshot(&self) -> (serde_json::Value, crate::DisplayedRequests) {
        let mut state = self.shared.lock().unwrap();
        let (events, displayed) = state.traffic.displayed();
        (state.state_with_events(events), displayed)
    }

    pub fn set_otlp(&self, enabled: bool) {
        let mut state = self.shared.lock().unwrap();
        if state.traces.is_some() != enabled {
            state.traces = enabled.then(crate::otlp::Traces::default);
            state.trace_revision = state.trace_revision.wrapping_add(1);
            state.changes.send_modify(|n| *n = n.wrapping_add(1));
        }
    }

    pub fn set_history_limit(&self, limit: usize) {
        self.shared.lock().unwrap().traffic.set_limit(limit);
    }

    pub fn overview(&self) -> serde_json::Value {
        let mut state = self.shared.lock().unwrap();
        let projects = state.project_list(false);
        json!({"projects":projects,"roots":state.config.roots,"idle_minutes":state.config.idle_minutes,"otlp":state.traces.is_some(),"https":state.tls.is_some()})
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

fn valid_local_sni(name: &str) -> bool {
    name.len() <= 253
        && name.ends_with(".localhost")
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        })
}

fn is_local_connection(peer: std::net::SocketAddr, local: std::net::SocketAddr) -> bool {
    peer.ip().is_loopback() && local.ip().is_loopback()
}

async fn bind_with_fallback(
    preferred: impl std::future::Future<Output = std::io::Result<TcpListener>>,
    fallback: std::net::SocketAddr,
) -> std::io::Result<TcpListener> {
    match preferred.await {
        Ok(listener) => Ok(listener),
        Err(_) => TcpListener::bind(fallback).await,
    }
}

async fn bind_sites(port: u16, https: bool) -> Result<TcpListener> {
    let fallback = ([127, 0, 0, 1], port + 1).into();
    if https && port == crate::DEFAULT_ADMIN_PORT {
        Ok(bind_with_fallback(bind_preferred(), fallback).await?)
    } else {
        Ok(TcpListener::bind(fallback).await?)
    }
}

#[cfg(not(target_os = "macos"))]
async fn bind_preferred() -> std::io::Result<TcpListener> {
    TcpListener::bind(("127.0.0.1", 443)).await
}

#[cfg(target_os = "macos")]
async fn bind_preferred() -> std::io::Result<TcpListener> {
    use std::os::fd::AsRawFd;

    // On Darwin an unprivileged low port needs a wildcard bind. Restrict it to lo0 first.
    let socket = tokio::net::TcpSocket::new_v4()?;
    let index = unsafe { libc::if_nametoindex(c"lo0".as_ptr()) };
    if index == 0
        || unsafe {
            libc::setsockopt(
                socket.as_raw_fd(),
                libc::IPPROTO_IP,
                libc::IP_BOUND_IF,
                (&raw const index).cast(),
                std::mem::size_of_val(&index) as _,
            )
        } != 0
    {
        return Err(std::io::Error::last_os_error());
    }
    socket.set_reuseaddr(true)?;
    socket.bind(([0, 0, 0, 0], 443).into())?;
    socket.listen(128)
}

pub(crate) async fn serve_https(
    socket: TcpStream,
    acceptor: tokio_rustls::TlsAcceptor,
    state: Shared,
    admin_port: u16,
    site_port: u16,
    source: Option<String>,
) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    let hello = tokio_rustls::LazyConfigAcceptor::new(
        tokio_rustls::rustls::server::Acceptor::default(),
        socket,
    );
    let Ok(Ok(hello)) = tokio::time::timeout_at(deadline, hello).await else {
        return;
    };
    let name = hello
        .client_hello()
        .server_name()
        .map(str::to_ascii_lowercase);
    if let Some(id) = source.as_deref() {
        let Some(domain) = name.as_deref().filter(|domain| valid_local_sni(domain)) else {
            return;
        };
        let st = state.lock().unwrap();
        // Some clients finish TLS before checking the hostname and send no HTTP request.
        if !st
            .projects
            .iter()
            .any(|p| p.worker_of.is_none() && p.domain == domain)
        {
            let host = crate::site_address::authority(domain, site_port, true);
            st.traffic
                .tls_failure(id, host.clone(), format!("unrouted:{host}"), site_port);
            return;
        }
    }
    let handshake = hello.into_stream(acceptor.config().clone());
    if let Ok(Ok(stream)) = tokio::time::timeout_at(deadline, handshake).await {
        handle(stream, state, admin_port, Some(site_port), source.zip(name)).await;
    } else if let Some(name) = name.filter(|n| valid_local_sni(n)) {
        let host = crate::site_address::authority(&name, site_port, true);
        let st = state.lock().unwrap();
        let target = st
            .projects
            .iter()
            .find(|p| p.worker_of.is_none() && p.domain == name)
            .map(|p| st.receiver(&p.id).to_owned())
            .unwrap_or_else(|| format!("unrouted:{host}"));
        st.traffic.tls_failure(
            source.as_deref().unwrap_or("Client"),
            host,
            target,
            site_port,
        );
    }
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
    let sites = bind_sites(port, https).await?;
    let site_port = sites.local_addr()?.port();
    let dir = crate::home()?;
    let tls = if https {
        Some(Certificates::open(&dir)?)
    } else {
        None
    };
    let mut state = State::open(dir, site_port, tls.clone())?;
    state.admin_port = port;
    let shared = Arc::new(Mutex::new(state));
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
                tokio::spawn(handle(socket?.0,shared.clone(),port,None,None));
            }
            socket = sites.accept() => {
                let (socket, peer)=socket?;
                if !socket.local_addr().is_ok_and(|local| is_local_connection(peer, local)) { continue; }
                if let Some(tls) = &tls {
                    tokio::spawn(serve_https(socket, tls.acceptor(), shared.clone(), port, site_port, None));
                } else {
                    tokio::spawn(handle(socket, shared.clone(), port, Some(site_port),None));
                }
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
    shared
        .lock()
        .unwrap()
        .closing
        .store(true, std::sync::atomic::Ordering::Relaxed);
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

    #[tokio::test]
    async fn occupied_preferred_listener_uses_fallback() -> Result<()> {
        let occupied = TcpListener::bind(("127.0.0.1", 0)).await?;
        let preferred = occupied.local_addr()?;
        let listener =
            bind_with_fallback(TcpListener::bind(preferred), ([127, 0, 0, 1], 0).into()).await?;
        assert_ne!(listener.local_addr()?.port(), preferred.port());
        assert!(listener.local_addr()?.ip().is_loopback());
        Ok(())
    }

    #[test]
    fn implicit_origin_ports_and_local_connections() {
        assert_eq!(
            effective_port(&"https://app.localhost/path".parse().unwrap()),
            Some(443)
        );
        assert_eq!(
            effective_port(&"http://app.localhost/path".parse().unwrap()),
            Some(80)
        );
        assert_eq!(
            effective_port(&"https://app.localhost:1234/path".parse().unwrap()),
            Some(1234)
        );
        let local = "127.0.0.1:1234".parse().unwrap();
        let remote = "192.0.2.1:1234".parse().unwrap();
        assert!(is_local_connection(local, local));
        assert!(!is_local_connection(remote, local));
        assert!(!is_local_connection(local, remote));
    }

    #[test]
    fn dashboard_and_documentation_share_the_bound_site_origin() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let tls = Certificates::open(dir.path())?;
        let mut state = State::open(dir.path().into(), 443, Some(tls))?;
        state.projects.push(crate::Project {
            id: "docs".into(),
            domain: "docs.localhost".into(),
            open_path: Some("/api/documentation".into()),
            ..Default::default()
        });
        for (port, origin) in [
            (443, "https://docs.localhost"),
            (47832, "https://docs.localhost:47832"),
            (49511, "https://docs.localhost:49511"),
        ] {
            state.port = port;
            let site = &state.project_list(false)[0];
            assert_eq!(site["url"], origin);
            assert_eq!(site["open_url"], format!("{origin}/api/documentation"));
        }
        Ok(())
    }

    #[test]
    fn snapshot_matches_state() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let state = State::open(dir.path().into(), 47100, None)?;
        let desktop = Desktop {
            changes: state.changes.clone(),
            shared: Arc::new(Mutex::new(state)),
        };
        assert!(desktop.certificate().is_err());
        assert!(desktop.renew_certificate().is_err());
        let (snapshot, displayed) = desktop.snapshot();
        assert_eq!(snapshot, desktop.request("state", json!({}))?);
        assert!(displayed.detail(1).is_none());
        fn send_sync<T: Send + Sync>() {}
        send_sync::<crate::DisplayedRequests>();
        Ok(())
    }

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
            handle(socket, shared, port, None, None).await;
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
