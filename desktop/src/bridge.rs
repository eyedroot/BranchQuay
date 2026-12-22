use crate::{Page, State};
use branchquay::Desktop;
use rune::AppHandle;
use serde_json::{Value, json};
use std::{sync::mpsc as sync, thread, time::Duration};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::{Instant, sleep_until};

pub fn port() -> u16 {
    #[cfg(feature = "preview")]
    if std::env::var_os("BRANCHQUAY_HOME").is_some()
        && let Ok(value) = std::env::var("BRANCHQUAY_PREVIEW_PORT")
    {
        return value.parse().unwrap_or(0);
    }
    std::env::var("BRANCHQUAY_PORT")
        .map_or(branchquay::DEFAULT_ADMIN_PORT, |v| v.parse().unwrap_or(0))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Interest {
    Paused,
    Logs(String),
    Usage,
    Traffic(Option<u64>),
    VisibleTraffic(Option<u64>),
    Services(bool),
    DockerSettings,
    Settings,
}
impl Interest {
    fn interval(&self) -> Option<Duration> {
        match self {
            Self::Services(true) | Self::Logs(_) => Some(Duration::from_secs(2)),
            Self::Services(false) | Self::Traffic(_) => Some(Duration::from_secs(15)),
            _ => None,
        }
    }
}

pub struct Client {
    pub(crate) engine: Desktop,
    pub certificates: mpsc::Sender<crate::certificates::Request>,
    commands: mpsc::Sender<(&'static str, Value)>,
    view: watch::Sender<Interest>,
}
impl Client {
    pub fn send(&self, op: &'static str, input: Value) -> bool {
        self.commands.try_send((op, input)).is_ok()
    }
    pub fn refresh(&self) {
        self.view.send_modify(|_| {});
    }
    pub fn watch(&self, interest: Interest) {
        self.view.send_if_modified(|v| {
            if *v == interest {
                return false;
            }
            *v = interest;
            true
        });
    }
}

pub struct Session {
    stop: Option<oneshot::Sender<()>>,
    worker: Option<thread::JoinHandle<()>>,
    server: Option<thread::JoinHandle<Result<(), String>>>,
    shutdown: Option<oneshot::Sender<()>>,
}

impl Session {
    pub fn start(app: AppHandle<State>, row_count: usize) -> Result<(Self, Client, Value), String> {
        let (up, ready) = sync::channel();
        let (shutdown, request) = oneshot::channel();
        let server = thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(3)
                .enable_all()
                .build()
                .map_err(|e| e.to_string())?;
            runtime
                .block_on(branchquay::serve_desktop(port(), true, request, up))
                .map_err(|e| format!("{e:#}"))
        });
        let mut session = Self {
            server: Some(server),
            shutdown: Some(shutdown),
            stop: None,
            worker: None,
        };
        let engine = match ready.recv_timeout(Duration::from_secs(30)) {
            Ok(engine) => engine,
            Err(e) => {
                session.close()?;
                return Err(format!("Local server startup failed ({e})"));
            }
        };
        engine.set_history_limit(row_count);
        let changes = engine.subscribe();
        let snapshot = engine.overview();
        let update_engine = engine.clone();
        crate::update_resume::start(engine.clone(), app.clone());
        let (commands, rx) = mpsc::channel(2);
        let (view, interest) = watch::channel(Interest::Paused);
        let (stop, stopped) = oneshot::channel();
        let (certificates, actions) = mpsc::channel(1);
        let worker_runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .map_err(|e| e.to_string())?;
        worker_runtime.spawn(crate::certificates::worker(
            engine.clone(),
            app.clone(),
            actions,
        ));
        session.worker = Some(thread::spawn(move || {
            worker_runtime.block_on(pump(engine, app, rx, interest, changes, stopped));
        }));
        session.stop = Some(stop);
        Ok((
            session,
            Client {
                engine: update_engine,
                commands,
                view,
                certificates,
            },
            snapshot,
        ))
    }

    fn close(&mut self) -> Result<(), String> {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(shutdown) = self.shutdown.take() {
            let _ = shutdown.send(());
        }
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        if let Some(server) = self.server.take() {
            return server
                .join()
                .map_err(|_| "Local server exited unexpectedly".to_owned())?;
        }
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Err(error) = self.close() {
            eprintln!("Server shutdown failed: {error}");
        }
    }
}

enum Delivery {
    Result(&'static str, Result<Value, String>),
    Snapshot(Value, Option<branchquay::DisplayedRequests>),
    Detail(u64, Value),
    Services(Value),
    Logs(String, Value),
    Metrics(crate::usage::Sample),
    Error(String),
}

impl Delivery {
    fn apply(self, s: &mut State) -> bool {
        match self {
            Self::Result(op, result) => s.completed(op, result),
            _ if !(s.active()
                || (s.traffic_visible()
                    && matches!(&self, Self::Snapshot(..) | Self::Detail(..)))) =>
            {
                return false;
            }
            Self::Snapshot(snapshot, displayed) => {
                if s.page == Page::Services
                    || (s.page == Page::Traffic) != snapshot.get("events").is_some()
                {
                    return false;
                }
                if s.snapshot == snapshot && (s.page != Page::Traffic || s.traffic.ready()) {
                    return false;
                }
                s.update_snapshot(snapshot);
                if !s.traffic.holding_rows()
                    && let Some(displayed) = displayed
                {
                    s.traffic.displayed = displayed;
                }
            }
            Self::Detail(id, value) => {
                if s.page != Page::Traffic || !s.traffic.receive(id, value) {
                    return false;
                }
            }
            Self::Services(value) => {
                if !matches!(s.page, Page::Services | Page::Traffic | Page::Settings) {
                    return false;
                }
                if !s.services.changed(&value) {
                    return false;
                }
                s.services.receive("services/list", value);
            }
            Self::Logs(id, value) => {
                if s.page != Page::Logs || s.projects.log_id() != Some(id.as_str()) {
                    return false;
                }
                if !s.projects.logs(&id, value) {
                    return false;
                }
            }
            Self::Metrics(sample) => {
                if !matches!(s.page, Page::Traffic | Page::Usage) {
                    return false;
                }
                s.usage.push(sample);
            }
            Self::Error(message) => s.error(message),
        }
        s.sync_interest();
        true
    }
}

fn collect(
    engine: &Desktop,
    interest: &Interest,
    refresh_services: bool,
    batch: &mut Vec<Delivery>,
) -> Result<(), String> {
    let read = |op, input| engine.request(op, input).map_err(|e| e.to_string());
    match interest {
        Interest::Paused | Interest::Usage => {}
        Interest::Services(_) => batch.push(Delivery::Services(read("services/list", json!({}))?)),
        Interest::Traffic(selected) | Interest::VisibleTraffic(selected) => {
            let (snapshot, displayed) = engine.snapshot();
            if let Some(id) = selected
                && let Ok(detail) = read("traffic", json!({"trace_id":id}))
            {
                batch.push(Delivery::Detail(*id, detail));
            }
            batch.push(Delivery::Snapshot(snapshot, Some(displayed)));
            if refresh_services && let Ok(data) = read("services/list", json!({})) {
                batch.push(Delivery::Services(data));
            }
        }
        Interest::DockerSettings => {
            batch.push(Delivery::Snapshot(engine.overview(), None));
            batch.push(Delivery::Services(read(
                "services/list",
                json!({"details":true}),
            )?));
        }
        Interest::Settings => batch.push(Delivery::Snapshot(engine.overview(), None)),
        Interest::Logs(id) => {
            let (op, key) = id
                .strip_prefix("service:")
                .map_or(("logs", id.as_str()), |key| ("services/logs", key));
            let logs = read(op, json!({"id":key}))?;
            batch.push(Delivery::Logs(id.clone(), logs));
        }
    }
    Ok(())
}

fn operate(engine: &Desktop, op: &'static str, input: Value) -> Delivery {
    if op == "otlp" {
        let enabled = input["enabled"] == true;
        engine.set_otlp(enabled);
        return Delivery::Result(op, Ok(json!(enabled)));
    }
    if op == "export-traffic" {
        return Delivery::Result(op, crate::traffic::export::write(&input));
    }
    if op == "preview-folder" {
        return Delivery::Result(
            op,
            branchquay::import::preview(&input).map_err(|e| format!("{e:#}")),
        );
    }
    if op == "rows" {
        engine.set_history_limit(input.as_u64().unwrap_or(80) as usize);
        return Delivery::Result(op, Ok(Value::Null));
    }
    if op.starts_with("env/") {
        return Delivery::Result(op, crate::environment::operation(engine, op, input));
    }
    let result = if op == "trust-only" {
        engine.request("trust", input)
    } else if op == "trust" {
        engine
            .request("trust", input.clone())
            .and_then(|_| engine.request("start", input))
    } else {
        engine.request(op, input)
    };
    Delivery::Result(op, result.map_err(|e| format!("{e:#}")))
}

async fn pump(
    engine: Desktop,
    app: AppHandle<State>,
    mut commands: mpsc::Receiver<(&'static str, Value)>,
    mut view: watch::Receiver<Interest>,
    mut changes: watch::Receiver<u64>,
    mut stopped: oneshot::Receiver<()>,
) {
    let mut interest = Interest::Paused;
    let mut refresh = None;
    let mut due = None;
    let mut jobs = tokio::task::JoinSet::new();
    let mut next_metrics = Instant::now();
    let mut next_services = Instant::now();
    loop {
        let show_usage = matches!(interest, Interest::Traffic(_) | Interest::Usage);
        let deadline = refresh
            .into_iter()
            .chain(due)
            .chain(show_usage.then_some(next_metrics))
            .min();
        let mut batch = Vec::new();
        let mut force = false;
        let mut refresh_engine = false;
        tokio::select! {
            biased;
            _ = &mut stopped => break,
            command = commands.recv(), if jobs.is_empty() => {
                let Some((op, input)) = command else { break };
                let client = engine.clone();
                jobs.spawn_blocking(move || (op, operate(&client, op, input)));
                continue;
            }
            Some(result) = jobs.join_next(), if !jobs.is_empty() => {
                match result {
                    Ok((op, delivery)) => {
                        batch.push(delivery);
                        if op.starts_with("services/") || op.starts_with("engine/") || op == "scan" {
                            next_services = Instant::now();
                        }
                        refresh_engine = op.starts_with("engine/") && interest == Interest::DockerSettings;
                        force = !refresh_engine && op != "services/credentials" && !view.has_changed().unwrap_or(true);
                    }
                    Err(e) => batch.push(Delivery::Result("operation", Err(e.to_string()))),
                }
            }
            changed = view.changed() => {
                if changed.is_err(){break;}
                interest = view.borrow_and_update().clone();
                refresh = None;
                due = None;
                force = true;
            }
            _ = sleep_until(deadline.unwrap_or_else(Instant::now)), if deadline.is_some() => {}
            event = changes.changed(), if refresh.is_none() && matches!(interest, Interest::Traffic(_) | Interest::VisibleTraffic(_) | Interest::Settings) => {
                if event.is_err(){break;}
                // Batch engine changes independently of Rune's display-rate animation clock.
                let delay = if matches!(interest, Interest::Settings) { 1000 } else { 50 };
                refresh = Some(Instant::now()+Duration::from_millis(delay));
                continue;
            }
        }
        let now = Instant::now();
        if matches!(interest, Interest::Traffic(_) | Interest::Usage) && now >= next_metrics {
            if let Some(sample) = crate::usage::sample() {
                batch.push(Delivery::Metrics(sample));
            }
            next_metrics = Instant::now() + Duration::from_secs(3);
        }
        let periodic = due.is_some_and(|time| time <= now);
        if interest != Interest::Paused && (force || periodic || refresh.is_some_and(|t| t <= now))
        {
            refresh = None;
            changes.borrow_and_update();
            let refresh_services = matches!(interest, Interest::Traffic(_)) && now >= next_services;
            if refresh_services {
                next_services = now + Duration::from_secs(15);
            }
            if let Err(error) = collect(&engine, &interest, refresh_services, &mut batch) {
                if matches!(interest, Interest::Services(_))
                    && error.contains("operation is in progress")
                {
                    refresh = Some(now + Duration::from_millis(750));
                } else {
                    batch.push(Delivery::Error(error));
                }
            }
            if periodic || force {
                due = interest.interval().map(|delay| Instant::now() + delay);
            }
        }
        if refresh_engine {
            // Release the command before polling Docker. An engine change can finish long before docker info.
            refresh = Some(Instant::now());
        }
        if batch.is_empty() {
            continue;
        }
        // Wait for the window before building another snapshot, even during a long drag.
        let (applied, ack) = oneshot::channel();
        app.update_if(move |s, tx| {
            tx.instant();
            let mut changed = false;
            for item in batch {
                let opened_file = matches!(&item, Delivery::Result("env/open" | "env/read", Ok(_)));
                changed |= item.apply(s);
                if opened_file && s.page == Page::Environment && s.env.visible(s) {
                    tx.focus("env-content", false);
                    tx.scroll_to("env-scroll", 0., 0.);
                }
            }
            let _ = applied.send(());
            changed
        });
        tokio::select! {
            _ = &mut stopped => break,
            _ = ack => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unfocused_workspace_receives_events_without_polling_or_replaying_hidden_history() {
        let mut s = State::default();
        let traffic = |id| {
            Delivery::Snapshot(
                json!({"events":[{"id":id,"from":"Browser","to":"api"}]}),
                None,
            )
        };
        assert!(traffic(1).apply(&mut s));
        s.blurred = true;
        s.activity();
        assert_eq!(s.interest().interval(), None);
        assert!(traffic(2).apply(&mut s));
        assert_eq!(s.snapshot["events"][0]["id"], 2);
        s.hidden = true;
        s.activity();
        assert!(!traffic(3).apply(&mut s));
        assert_eq!(s.snapshot["events"][0]["id"], 2);
        s.hidden = false;
        s.activity();
        assert!(traffic(3).apply(&mut s));
        assert_eq!(s.snapshot["events"][0]["id"], 3);
    }
}
