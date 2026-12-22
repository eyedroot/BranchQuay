#![forbid(unsafe_code)]

mod bridge;
mod certificates;
mod design;
mod environment;
mod import;
mod installation;
mod jump;
mod language;
mod layout;
mod placement;
mod projects;
mod release;
#[cfg(any(feature = "preview", test))]
mod scenes;
mod services;
mod settings;
mod shortcuts;
mod technology;
mod traffic;
mod update_resume;
mod update_view;
mod updates;
mod usage;
mod workspace;

use bridge::{Client, Interest, Session};
use design::*;
use language::Language;
use rune::{App, AppSpec, Cx, El, FileDialogOptions, Key, KeyEvent, Tx};
use serde_json::{Value, json};
use std::time::Duration;
use url::Url;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Page {
    #[default]
    Traffic,
    Services,
    Settings,
    Jump,
    Import,
    Logs,
    Trust,
    Usage,
    Environment,
}

#[derive(Default)]
struct State {
    client: Option<Client>,
    session: Option<Session>,
    snapshot: Value,
    projects: projects::Projects,
    services: services::Services,
    traffic: traffic::Traffic,
    page: Page,
    lang: Language,
    busy: bool,
    awaiting_first_frame: bool,
    blurred: bool,
    hidden: bool,
    layout: layout::Layout,
    usage: usage::Usage,
    settings: settings::Tab,
    certificates: certificates::Manager,
    updater: updates::Updater,
    tools: Vec<(&'static str, bool)>,
    rebinding: Option<usize>,
    jump: jump::Jump,
    import: import::Import,
    env: environment::Environment,
    review: Option<String>,
    settings_offset: [f32; 2],
    next_focus: Option<&'static str>,
    reveal_row: Option<(String, f32)>,
    warning: Option<String>,
    pick: bool,
    quit_confirmed: bool,
    clipboard: Option<String>,
    copied_until: Option<std::time::Instant>,
}

impl State {
    fn tr(&self, en: &'static str, ko: &'static str, ja: &'static str) -> &'static str {
        self.lang.translate(en, ko, ja)
    }
    fn set_language(&mut self, lang: Language) {
        self.lang = lang;
        if self.client.is_some()
            && let Err(err) = lang.save()
        {
            self.error(err);
        }
    }
    fn active(&self) -> bool {
        !self.blurred && !self.hidden
    }
    fn traffic_visible(&self) -> bool {
        !self.hidden && self.page == Page::Traffic
    }
    fn interest(&self) -> Interest {
        if self.awaiting_first_frame {
            return Interest::Paused;
        }
        if self.traffic_visible() && self.blurred {
            return Interest::VisibleTraffic(self.traffic.requested());
        }
        if !self.active() {
            return Interest::Paused;
        }
        match self.page {
            Page::Traffic => Interest::Traffic(self.traffic.requested()),
            Page::Services => Interest::Services(self.services.starting()),
            Page::Logs => self
                .projects
                .log_id()
                .map(|id| Interest::Logs(id.to_owned()))
                .unwrap_or(Interest::Paused),
            Page::Settings if self.settings == settings::Tab::Services => Interest::DockerSettings,
            Page::Settings => Interest::Settings,
            Page::Usage => Interest::Usage,
            Page::Environment | Page::Jump | Page::Import | Page::Trust => Interest::Paused,
        }
    }
    fn sync_interest(&self) {
        if let Some(c) = &self.client {
            c.watch(self.interest());
        }
    }
    fn activity(&mut self) {
        if !self.active() {
            self.services.conceal();
            self.env.conceal();
        }
        if !self.traffic_visible() {
            self.traffic.pause();
        }
        self.sync_interest();
    }
    fn navigate(&mut self, page: Page) {
        if page == self.page {
            return;
        }
        if self.page == Page::Services {
            self.services.leave();
        }
        if self.page == Page::Import {
            self.import = Default::default();
        }
        if self.page == Page::Environment {
            self.env = Default::default();
        }
        if self.page == Page::Logs {
            self.projects.end_log();
        }
        if self.page == Page::Trust {
            self.review = None;
        }
        self.rebinding = None;
        self.certificates.cancel_confirmation();
        if self.page != Page::Trust && page != Page::Trust {
            self.projects.dismiss();
        }
        self.traffic.pause();
        self.page = page;
        self.warning = None;
        self.next_focus = None;
        if page == Page::Jump {
            self.jump = Default::default();
            self.next_focus = Some("palette-input");
        }
        if page == Page::Settings && self.snapshot["roots"].as_array().is_none_or(Vec::is_empty) {
            self.settings = settings::Tab::Folders;
        }
        if page == Page::Settings && self.settings == settings::Tab::Status {
            installation::check_tools(self);
        }
        self.sync_interest();
    }
    fn open_palette(&mut self) {
        self.navigate(Page::Jump);
        self.next_focus = Some("palette-input");
    }
    fn dismiss_dialog(&mut self) {
        if self.page == Page::Settings && self.certificates.cancel_confirmation() {
            return;
        }
        if self.page == Page::Import && self.import.from_settings {
            projects::folder(self);
        } else {
            self.navigate(Page::Traffic);
        }
    }
    fn toggle(&mut self, page: Page) {
        self.navigate(if page == self.page {
            Page::Traffic
        } else {
            page
        });
    }
    fn toggle_sidebar(&mut self) {
        self.layout.collapsed = !self.layout.collapsed;
        self.save_layout();
    }
    fn reset_panels(&mut self) {
        let default = layout::Layout::default();
        self.layout.collapsed = false;
        self.layout.sidebar_width = default.sidebar_width;
        self.layout.detail_width = default.detail_width;
        self.layout.requests_height = 0.;
        self.traffic.reset_view();
        self.layout.settings_size = default.settings_size;
        self.settings_offset = [0., 0.];
        self.save_layout();
    }
    fn save_layout(&mut self) {
        if self.client.is_some() {
            let result = branchquay::home()
                .map_err(|e| e.to_string())
                .and_then(|dir| self.layout.save(&dir));
            if let Err(e) = result {
                self.error(e);
            }
        }
    }
    fn show_traffic(&mut self) {
        self.traffic.expand(false);
        self.navigate(Page::Traffic);
    }
    fn show_requests(&mut self) {
        self.traffic.expand(true);
        self.navigate(Page::Traffic);
    }
    fn toggle_feed(&mut self) {
        self.traffic.frozen = !self.traffic.frozen;
        self.traffic.pause();
        if let Some(client) = &self.client {
            client.refresh();
        }
    }
    fn search_requests(&mut self) {
        self.navigate(Page::Traffic);
        self.traffic.searching = true;
        self.next_focus = Some("traffic-search");
    }
    fn show_logs(&mut self) {
        if let Some((id, title)) = self.traffic.log_target(self) {
            self.open_logs(&id, &title);
        } else {
            self.navigate(Page::Logs);
        }
    }
    fn remember_site(&mut self, id: &str) {
        if self.layout.recent_sites.first().is_some_and(|v| v == id)
            || projects::lookup(self, id).is_none()
        {
            return;
        }
        self.layout.recent_sites.retain(|v| v != id);
        self.layout.recent_sites.insert(0, id.to_owned());
        self.layout.recent_sites.truncate(8);
        self.save_layout();
    }
    fn select_node(&mut self, id: &str) {
        self.remember_site(id);
        if self.page == Page::Logs {
            self.traffic.set_node(Some(id));
            self.show_logs();
            self.sync_interest();
            return;
        }
        let clear = self.traffic.node() == Some(id) && !self.traffic.has_request();
        self.traffic.set_node(if clear { None } else { Some(id) });
        self.projects.dismiss();
        self.warning = None;
        self.sync_interest();
    }
    fn select_edge(&mut self, from: &str, to: &str) {
        self.projects.dismiss();
        self.traffic.set_edge(from, to);
        self.sync_interest();
    }
    fn reveal(&mut self, id: &str) {
        self.navigate(Page::Traffic);
        self.traffic.set_node(Some(id));
        projects::reveal(self, id);
        self.remember_site(id);
        self.layout.collapsed = false;
        self.reveal_row = Some((id.into(), projects::row_offset(self, id)));
        self.sync_interest();
    }
    fn node_panel(&self, p: Palette, width: f32) -> El {
        projects::inspector(self, p, width)
    }
    fn open_logs(&mut self, id: &str, title: &str) {
        self.projects.begin_log(id, title);
        self.navigate(Page::Logs);
    }
    fn update_snapshot(&mut self, mut value: Value) {
        if value.get("events").is_none() {
            for key in [
                "events",
                "capture",
                "containers",
                "tracking",
                "history_epoch",
                "trace_revision",
            ] {
                if let Some(v) = self.snapshot.get_mut(key) {
                    value[key] = v.take();
                }
            }
        }
        if self.page == Page::Traffic {
            if value["history_epoch"] != self.snapshot["history_epoch"] {
                self.traffic.clear();
            }
            if value["trace_revision"] != self.snapshot["trace_revision"] && value["otlp"] == true {
                self.traffic.refresh_trace();
            }
            self.traffic.reconcile(
                &self.snapshot,
                &value,
                self.layout.motion && self.traffic_visible(),
            );
            if self.traffic.holding_rows() && self.snapshot.get("events").is_some() {
                value["events"] = self.snapshot["events"].take();
            }
        }
        if let Some(id) = self.traffic.node()
            && self.snapshot["projects"]
                .as_array()
                .is_some_and(|a| a.iter().any(|p| p["id"] == id))
            && !value["projects"]
                .as_array()
                .is_some_and(|a| a.iter().any(|p| p["id"] == id))
        {
            self.traffic.set_node(None);
        }
        let inventory_changed = self.snapshot["roots"] != value["roots"]
            || self.snapshot["projects"].as_array().map(Vec::len)
                != value["projects"].as_array().map(Vec::len);
        self.snapshot = value;
        if inventory_changed {
            projects::prune_folds(self);
        }
    }
    fn error(&mut self, message: String) {
        self.warning = Some(message);
    }
    fn request(&mut self, op: &'static str, input: Value) {
        if self.busy {
            return;
        }
        self.warning = None;
        if let Some(c) = &self.client {
            if c.send(op, input) {
                self.busy = true;
            } else {
                self.error(
                    self.tr(
                        "The local engine is busy.",
                        "로컬 엔진이 작업 중입니다.",
                        "ローカルエンジンが処理中です。",
                    )
                    .into(),
                );
            }
        }
    }
    fn completed(&mut self, op: &'static str, result: Result<Value, String>) {
        self.busy = false;
        if op == "preview-folder" {
            import::receive(self, result);
            return;
        }
        match result {
            Ok(value) if op.starts_with("services/") => {
                if self.page == Page::Services || self.page == Page::Settings {
                    self.services.receive(op, value);
                }
                if !self.active() {
                    self.services.conceal();
                }
            }
            Ok(value) if op.starts_with("env/") => {
                if self.page == Page::Environment {
                    self.env.receive(op, value);
                    if !self.active() {
                        self.env.conceal();
                    }
                }
            }
            Ok(_) if matches!(op, "trust" | "trust-only") => {
                if self.page == Page::Trust {
                    self.navigate(Page::Traffic);
                }
            }
            Ok(value) if op == "worktree-route" => {
                if let Some(receiver) = value["receiver"].as_str()
                    && self.projects.route_applied(self.traffic.node())
                {
                    self.traffic.set_node(Some(receiver));
                    self.remember_site(receiver);
                    self.sync_interest();
                }
            }
            Ok(_) if op == "add" => {
                self.projects.finish_edit();
                if self.page == Page::Import
                    || (self.page == Page::Settings && self.settings == settings::Tab::Folders)
                {
                    self.projects.reset_search();
                    self.navigate(Page::Traffic);
                }
            }
            Ok(_) if op == "clear" => self.traffic.clear(),
            Ok(value) if op == "otlp" => {
                if value == false {
                    self.traffic.forget_traces();
                }
            }
            Ok(_) => {}
            Err(e) => {
                if op.starts_with("services/") {
                    self.services.conceal();
                }
                self.error(e);
            }
        }
    }
    fn refresh(&mut self) {
        self.warning = None;
        if self.page == Page::Settings && self.settings == settings::Tab::Status {
            installation::check_tools(self);
        } else if matches!(self.page, Page::Logs | Page::Services)
            || matches!(self.interest(), Interest::DockerSettings)
        {
            if let Some(c) = &self.client {
                c.refresh()
            }
        } else if self.page == Page::Traffic || self.page == Page::Settings {
            self.request("scan", json!({}));
        }
    }
    fn pick_folder(&mut self) {
        self.pick = true;
    }
    fn copy(&mut self, value: &str) {
        self.clipboard = Some(value.to_owned());
    }
    fn finish_action(&mut self, tx: &mut Tx) {
        tx.instant();
        if std::mem::take(&mut self.quit_confirmed) {
            tx.quit();
            return;
        }
        if let Some(key) = self.next_focus.take() {
            tx.focus(key, false);
        }
        if let Some((id, y)) = self.reveal_row.take() {
            tx.scroll_to("project-list", 0., y);
            tx.scroll_into_view(format!("project-{id}"));
        }
        if let Some(value) = self.clipboard.take() {
            tx.copy(value);
            self.copied_until = Some(std::time::Instant::now() + Duration::from_millis(1400));
            tx.wake_after(Duration::from_millis(1400));
        }
        if std::mem::take(&mut self.pick) {
            tx.open_folder(
                FileDialogOptions {
                    title: self
                        .tr(
                            "Choose a project folder",
                            "프로젝트 폴더 선택",
                            "プロジェクトフォルダを選択",
                        )
                        .into(),
                    ..Default::default()
                },
                move |s: &mut State, result, tx| match result {
                    Ok(Some(path)) => {
                        let path = path.to_string_lossy().into_owned();
                        import::begin(s, path);
                        s.finish_action(tx);
                    }
                    Ok(None) => {}
                    Err(e) => s.error(e.to_string()),
                },
            );
        }
        self.sync_interest();
    }
    fn open_url(&mut self, address: &str) {
        if !allowed(address)
            && !projects::sites(self).iter().any(|site| {
                let (Some(base), Some(path)) = (site["url"].as_str(), site["open_path"].as_str())
                else {
                    return false;
                };
                site["open_url"] == address
                    && allowed(base)
                    && base.starts_with("https://")
                    && path.starts_with('/')
                    && !path.starts_with("//")
                    && path
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'/' | b'_' | b'-'))
                    && address.strip_prefix(base) == Some(path)
            })
        {
            self.error(
                self.tr(
                    "Unsupported address",
                    "지원하지 않는 주소입니다.",
                    "未対応のアドレス",
                )
                .into(),
            );
            return;
        }
        if self.client.is_some() {
            match std::process::Command::new("/usr/bin/open")
                .arg(address)
                .status()
            {
                Ok(status) if status.success() => {}
                _ => self.error(
                    self.tr(
                        "Could not open link",
                        "링크를 열 수 없습니다.",
                        "リンクを開けませんでした",
                    )
                    .into(),
                ),
            }
        }
    }
}

fn allowed(address: &str) -> bool {
    let Ok(url) = Url::parse(address) else {
        return false;
    };
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    match (url.scheme(), url.host_str(), url.port()) {
        ("https", Some("supabase.com"), None) => url
            .path()
            .strip_prefix("/dashboard/project/")
            .is_some_and(|id| {
                !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
            }),
        ("https", Some(host), port) => {
            host.ends_with(".localhost")
                && (port.is_none() || port == bridge::port().checked_add(1))
                && url.path() == "/"
        }
        ("http", Some("127.0.0.1"), Some(1..)) => url.path() == "/",
        _ => false,
    }
}

fn on_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    let normalized = shortcuts::physical_command(ev, tx.physical_key());
    let ev = normalized.as_ref().unwrap_or(ev);
    if s.updater.open {
        match ev.key {
            Key::Escape | Key::Command('w') => updates::later(s),
            Key::Command('q') if s.updater.phase != updates::Phase::Installing => tx.quit(),
            _ => return false,
        }
        tx.instant();
        return true;
    }
    if s.page == Page::Environment {
        if environment::on_key(s, ev, tx) {
            return true;
        }
        if s.env.dirty() || s.busy {
            return false;
        }
    }
    if s.page == Page::Jump && jump::on_key(s, ev, tx) {
        return true;
    }
    if s.page == Page::Traffic && traffic::on_key(s, ev, tx) {
        return true;
    }
    if shortcuts::handle(s, ev) {
        s.finish_action(tx);
        return true;
    }
    match ev.key {
        Key::Command('1') => s.show_traffic(),
        Key::Command('2') => s.show_requests(),
        Key::Command('3') => s.show_logs(),
        Key::Command('f') if s.page == Page::Traffic => s.search_requests(),
        Key::Command('r') => s.refresh(),
        Key::Command('o') => {
            s.navigate(Page::Traffic);
            s.pick_folder();
        }
        Key::Command('+' | '=' | '-' | '0') => {
            s.layout.font_size = match ev.key {
                Key::Command('-') => s.layout.font_size.saturating_sub(1).max(10),
                Key::Command('0') => 13,
                _ => (s.layout.font_size + 1).min(20),
            };
            s.save_layout();
        }
        Key::Command('w') if s.page != Page::Traffic => s.dismiss_dialog(),
        Key::Command('w') => tx.close_window(),
        Key::Command('q') => tx.quit(),
        Key::Escape => {
            if s.warning.take().is_none() {
                if s.page == Page::Traffic {
                    if !s.projects.escape() && !s.traffic.escape() {
                        return false;
                    }
                } else if !(s.page == Page::Services && s.services.escape()) {
                    s.dismiss_dialog();
                }
            }
        }
        _ => return false,
    }
    s.finish_action(tx);
    true
}

fn view(s: &State, cx: &mut Cx<State>) -> El {
    set_typography(&s.layout);
    let p = s.layout.colors(cx.system_dark());
    let (w, h) = cx.window_size();
    workspace::view(
        s,
        p,
        w,
        h,
        !cx.is_reduced_motion() && s.layout.motion && s.traffic_visible(),
    )
}

fn main() {
    if let Err(e) = run() {
        eprintln!("BranchQuay could not start: {e}");
        std::process::exit(1);
    }
}

fn ensure_tool_paths() -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let old_path = std::env::var_os("PATH").unwrap_or_default();
    let mut paths: Vec<_> = std::env::split_paths(&old_path).collect();
    if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) {
        for relative in [
            ".cargo/bin",
            ".local/bin",
            ".local/share/mise/shims",
            ".docker/bin",
        ] {
            let path = home.join(relative);
            if !paths.contains(&path) {
                paths.push(path);
            }
        }
    }
    for path in [
        "/opt/homebrew/bin",
        "/usr/local/bin",
        "/Applications/Docker.app/Contents/Resources/bin",
    ] {
        let path = std::path::PathBuf::from(path);
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    let path = std::env::join_paths(paths).map_err(|e| e.to_string())?;
    // Finder does not inherit the shell's tool paths. Re-exec before creating any workers.
    if old_path != path {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        return Err(std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            .env("PATH", path)
            .exec()
            .to_string());
    }
    Ok(())
}

fn run() -> Result<(), String> {
    match std::env::args_os()
        .nth(1)
        .as_deref()
        .and_then(|s| s.to_str())
    {
        Some("--apply-update") => return release::apply(),
        Some("--stage-warm") => return Ok(()),
        Some("--version") => {
            println!("{}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        _ => {}
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("mcp")) {
        let args: Vec<_> = std::env::args_os().skip(2).collect();
        let port = match args.as_slice() {
            [] => bridge::port(),
            [flag, value] if flag == "--port" => value
                .to_str()
                .and_then(|v| v.parse::<u16>().ok())
                .unwrap_or(0),
            _ => return Err("Expected mcp [--port NUMBER]".into()),
        };
        if !(1..u16::MAX).contains(&port) {
            return Err("Port must be between 1 and 65534".into());
        }
        return branchquay::client::mcp(port).map_err(|e| e.to_string());
    }
    ensure_tool_paths()?;
    rune::handoff::enter_if_not_yet();
    rune::set_app_id(release::BUNDLE_ID);
    let app = App::new(AppSpec::<State> {
        min_size: Some((820., 590.)),
        on_key: Some(on_key),
        poll: Some(|s, _, tx| {
            if let Some(deadline) = s.copied_until {
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                if left.is_zero() {
                    s.copied_until = None;
                    return true;
                }
                tx.wake_after(left);
            }
            false
        }),
        #[cfg(feature = "preview")]
        scenes: scenes::SCENES,
        ..AppSpec::new("BranchQuay", (1280., 820.), State::default, view)
    })
    .menu_item(
        rune::MenuItem::new("Check for Updates…", |s: &mut State, tx: &mut Tx| {
            updates::check(s);
            tx.instant();
        })
        .id("updates-check")
        .menu("Updates"),
    )
    .on_placement(|s, window, _| {
        if let Some(frame) = placement::Frame::capture(window) {
            s.layout.window = Some(frame);
        }
        false
    })
    .on_focus(|s, focused, tx| {
        tx.instant();
        s.blurred = !focused;
        if focused && s.page == Page::Settings && s.settings == settings::Tab::Status {
            certificates::check(s);
        }
        s.activity();
    })
    .on_visibility(|s, visible, tx| {
        tx.instant();
        s.hidden = !visible;
        s.activity();
    })
    .on_close_request(|s, tx| {
        if s.updater.phase == updates::Phase::Installing
            || (s.page == Page::Environment && s.env.defer_exit())
        {
            tx.instant();
            rune::CloseResponse::Defer
        } else {
            rune::CloseResponse::Close
        }
    })
    .on_quit_request_with_reason(|s, reason, tx| {
        if reason != rune::QuitReason::SessionEnd
            && ((s.updater.phase == updates::Phase::Installing && !s.updater.handed_off)
                || (s.page == Page::Environment && s.env.defer_exit()))
        {
            tx.instant();
            rune::QuitResponse::Defer
        } else {
            rune::QuitResponse::Quit
        }
    })
    .on_quit(|s, _| {
        if s.layout.window.is_some() {
            s.save_layout();
        }
        s.client = None;
        s.updater = updates::Updater::default();
        // Rune skips the background cleanup hook when macOS ends the login session.
        if rune::session_ending() {
            drop(s.session.take());
        }
    })
    .on_quit_cleanup(Duration::from_secs(120), |s, cleanup, _| {
        if let Some(session) = s.session.take() {
            std::thread::spawn(move || {
                drop(session);
                cleanup.finish();
            });
        }
    })
    .release_gpu_when_minimized(Duration::from_secs(30));

    let live_preview = cfg!(feature = "preview")
        && std::env::var_os("BRANCHQUAY_HOME").is_some()
        && std::env::args_os().any(|v| v == "--realtime");
    if rune::is_headless() && !live_preview {
        return app.try_run();
    }
    let layout = layout::Layout::load();
    let (session, client, snapshot) = Session::start(app.handle(), layout.row_count)?;
    let lang = Language::load();
    let app = if let Some(window) = layout.window.and_then(placement::Frame::restore) {
        app.window_placement(window)
    } else {
        app
    };
    let ready = app.handle();
    let update_handle = app.handle();
    app.on_ready(move |_| {
        let handle = update_handle.clone();
        ready.update_if(move |s, _| {
            if let Some(client) = s.client.as_ref() {
                s.updater = updates::start(handle, client.engine.clone());
            }
            s.awaiting_first_frame = false;
            s.sync_interest();
            false
        });
    })
    .init(move || State {
        client: Some(client),
        session: Some(session),
        snapshot,
        lang,
        layout,
        awaiting_first_frame: true,
        ..State::default()
    })
    .try_run()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opens_only_dashboard_and_local_routes() {
        for base in [
            "http://127.0.0.1:8050",
            "https://studio.localhost/",
            "https://studio.localhost:47832/",
            "https://supabase.com/dashboard/project/abc-2",
        ] {
            assert!(allowed(base), "{base}");
        }
        for address in [
            "file:///tmp/index",
            "https://studio.localhost.attacker.example:47832/",
            "https://supabase.com/dashboard/project/abc/billing",
            "http://foo@127.0.0.1:1234/",
            "https://foo.localhost:47832/x",
            "https://studio.localhost:47831/",
            "https://studio.localhost.example/",
            "http://localhost:1234/",
        ] {
            assert!(!allowed(address), "{address}");
        }
    }
    #[test]
    fn opens_only_the_registered_documentation_path_on_the_site() {
        let mut s = State {
            snapshot: json!({"projects":[{
                "id":"docs",
                "url":"https://docs.localhost",
                "open_url":"https://docs.localhost/api/reference",
                "open_path":"/api/reference"
            }]}),
            ..Default::default()
        };
        s.open_url("https://docs.localhost/api/reference");
        assert!(s.warning.is_none());
        for address in [
            "https://docs.localhost/other",
            "https://outside.example/api/reference",
            "https://docs.localhost/api/reference?key=value",
        ] {
            s.warning = None;
            s.open_url(address);
            assert!(s.warning.is_some());
        }
    }
    #[test]
    fn first_frame_precedes_live_updates_and_respects_hidden_windows() {
        let mut s = State {
            awaiting_first_frame: true,
            ..State::default()
        };
        assert_eq!(s.interest(), Interest::Paused);
        s.hidden = true;
        s.awaiting_first_frame = false;
        assert_eq!(s.interest(), Interest::Paused);
        s.hidden = false;
        assert_eq!(s.interest(), Interest::Traffic(None));
    }

    #[test]
    fn visible_traffic_remains_live_without_focus_until_occluded() {
        let mut s = State::default();
        s.navigate(Page::Traffic);
        assert_eq!(s.interest(), Interest::Traffic(None));
        s.blurred = true;
        assert_eq!(s.interest(), Interest::VisibleTraffic(None));
        s.hidden = true;
        assert_eq!(s.interest(), Interest::Paused);
        s.blurred = false;
        assert_eq!(s.interest(), Interest::Paused);
        s.hidden = false;
        assert_eq!(s.interest(), Interest::Traffic(None));
    }
}
