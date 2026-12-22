mod comparison;
pub(crate) mod export;
mod graph;
mod inspector;
mod query;
mod waterfall;

use crate::{State, design::*};
use rune::{El, ScrollSpec, TextEdit, Tx, col, el, spacer};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use time::{OffsetDateTime, UtcOffset};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Http,
    Tcp,
    Database,
    Errors,
    Slow,
    Pending,
    Code(u64),
}

impl Filter {
    fn accepts(self, event: &Value) -> bool {
        let status = event["status"].as_u64().unwrap_or(0);
        match self {
            Self::All => true,
            Self::Http => !tcp(event),
            Self::Tcp => tcp(event) && !Self::Database.accepts(event),
            Self::Database => {
                tcp(event)
                    && (matches!(event["port"].as_u64(), Some(25 | 465 | 587 | 1025))
                        || matches!(
                            string(event, "protocol"),
                            "PostgreSQL"
                                | "MySQL"
                                | "Redis"
                                | "MongoDB"
                                | "SQL Server"
                                | "MariaDB"
                                | "Oracle"
                                | "Cassandra"
                                | "ClickHouse"
                                | "AMQP"
                                | "Memcached"
                                | "RabbitMQ"
                                | "Kafka"
                                | "NATS"
                                | "SMTP"
                                | "Mail"
                        ))
            }
            Self::Slow => {
                !tcp(event)
                    && event["complete"] == true
                    && event["duration_ms"]
                        .as_u64()
                        .is_some_and(|ms| ms >= query::SLOW_MS)
            }
            Self::Errors => tls(event) || (!tcp(event) && status >= 400),
            Self::Pending => !tcp(event) && event["complete"] != true,
            Self::Code(n) => status / 100 == n,
        }
    }
}

#[derive(Default, PartialEq, Eq, Clone, Debug)]
enum Selection {
    #[default]
    All,
    Node(String),
    Edge(String, String),
}

impl Selection {
    fn accepts(&self, event: &Value) -> bool {
        match self {
            Self::All => true,
            Self::Node(id) => {
                event["from"] == *id
                    || event["to"] == *id
                    || event["source_project"] == *id
                    || event["target_project"] == *id
            }
            Self::Edge(from, to) => event["from"] == *from && event["to"] == *to,
        }
    }
}
#[derive(PartialEq, Eq)]
enum Prompt {
    Capture,
    Clear,
}

const FLIGHT: Duration = Duration::from_millis(720);
const MAX_FLIGHTS: usize = 24;
const PER_ROUTE: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FlightKind {
    Pending,
    Http,
    Tcp,
    Slow,
    Failed,
}

impl FlightKind {
    fn from_event(event: &Value) -> Self {
        if tcp(event) {
            Self::Tcp
        } else if Filter::Errors.accepts(event) {
            Self::Failed
        } else if event["complete"] != true {
            Self::Pending
        } else if Filter::Slow.accepts(event) {
            Self::Slow
        } else {
            Self::Http
        }
    }

    fn color(self, p: Palette) -> rune::Color {
        match self {
            Self::Pending | Self::Http => p.accent,
            Self::Tcp => p.green,
            Self::Slow => p.orange,
            Self::Failed => p.red,
        }
    }
}

struct Flight {
    id: u64,
    kind: FlightKind,
    from: String,
    to: String,
    start: Instant,
    delay: Duration,
}

pub(crate) struct Traffic {
    search: TextEdit,
    selection: Selection,
    selected: Option<u64>,
    detail: Option<Value>,
    historical: bool,
    refresh_trace: bool,
    tab: inspector::Tab,
    body_view: inspector::BodyView,
    prompt: Option<Prompt>,
    offset: UtcOffset,
    zoom: f32,
    pan: [f32; 2],
    pub(super) follow_selection: bool,
    page: usize,
    page_revision: u64,
    last_id: Option<u64>,
    flights: Vec<Flight>,
    #[cfg(test)]
    pub(crate) frame_time: Option<Instant>,
    pub(crate) frozen: bool,
    pressing: bool,
    pub(super) displayed: branchquay::DisplayedRequests,
    pinned: Option<Value>,
    comparison: comparison::Comparison,
    pub(crate) expanded: bool,
    pub(crate) searching: bool,
}

impl Default for Traffic {
    fn default() -> Self {
        Self {
            search: TextEdit::new(""),
            selection: Selection::All,
            selected: None,
            detail: None,
            historical: false,
            refresh_trace: false,
            tab: Default::default(),
            body_view: Default::default(),
            prompt: None,
            offset: UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC),
            zoom: 0.,
            pan: [0., 0.],
            follow_selection: false,
            page: 0,
            page_revision: 0,
            last_id: None,
            flights: Vec::new(),
            #[cfg(test)]
            frame_time: None,
            frozen: false,
            pressing: false,
            displayed: Default::default(),
            pinned: None,
            comparison: Default::default(),
            expanded: false,
            searching: false,
        }
    }
}

impl Traffic {
    fn visible_page(&self) -> usize {
        if self.page_revision == self.search.content_revision() {
            self.page
        } else {
            0
        }
    }

    fn show_page(&mut self, page: usize) {
        self.page = page;
        self.page_revision = self.search.content_revision();
    }

    pub fn log_target(&self, s: &State) -> Option<(String, String)> {
        let target = self
            .detail
            .as_ref()
            .and_then(|v| v["target_project"].as_str().or_else(|| v["to"].as_str()))
            .or_else(|| match &self.selection {
                Selection::Edge(_, to) => Some(to.as_str()),
                _ => self.node(),
            })?;
        let valid = crate::projects::lookup(s, target).is_some()
            || target
                .strip_prefix("service:")
                .is_some_and(|id| crate::projects::instances(s).iter().any(|v| v["id"] == id));
        valid.then(|| (target.to_owned(), caption(s, target)))
    }
    pub fn expand(&mut self, expanded: bool) {
        self.expanded = expanded;
        self.flights.clear();
    }
    pub fn reset_view(&mut self) {
        self.expanded = false;
        self.pan = [0., 0.];
        self.zoom = 0.;
    }
    pub fn node(&self) -> Option<&str> {
        match &self.selection {
            Selection::Node(id) => Some(id),
            _ => None,
        }
    }
    pub fn set_node(&mut self, id: Option<&str>) {
        self.close();
        self.follow_selection = id.is_some();
        self.selection = id.map_or(Selection::All, |id| Selection::Node(id.to_owned()));
        self.page = 0;
    }
    pub fn set_edge(&mut self, from: &str, to: &str) {
        self.choose(Selection::Edge(from.to_owned(), to.to_owned()));
    }
    pub fn has_request(&self) -> bool {
        self.selected.is_some()
    }
    pub fn has_selection(&self) -> bool {
        self.selection != Selection::All
    }
    pub fn ready(&self) -> bool {
        self.last_id.is_some()
    }
    pub fn holding_rows(&self) -> bool {
        self.frozen || self.pressing
    }

    pub fn pause(&mut self) {
        self.pressing = false;
        self.flights.clear();
        self.last_id = None;
    }
    pub fn close(&mut self) {
        self.selected = None;
        self.detail = None;
        self.body_view = Default::default();
        self.comparison = Default::default();
        self.historical = false;
        self.refresh_trace = false;
        self.tab = Default::default();
    }
    pub fn escape(&mut self) -> bool {
        if self.prompt.take().is_some() {
            return true;
        }
        if self.searching {
            self.searching = false;
            self.search = TextEdit::default();
            self.page = 0;
            return true;
        }
        if self.selected.is_some() {
            self.close();
            return true;
        }
        if self.selection != Selection::All {
            self.selection = Selection::All;
            return true;
        }
        false
    }
    fn choose(&mut self, selection: Selection) {
        self.close();
        self.selection = if selection == self.selection {
            Selection::All
        } else {
            selection
        };
        self.page = 0;
    }
    pub(super) fn open(&mut self, id: u64) {
        if self.selected == Some(id) {
            self.close();
            return;
        }
        self.detail = None;
        self.body_view = Default::default();
        self.comparison = Default::default();
        self.historical = false;
        self.refresh_trace = false;
        self.selected = Some(id);
    }
    pub fn forget_traces(&mut self) {
        self.refresh_trace = false;
        for detail in [&mut self.detail, &mut self.pinned].into_iter().flatten() {
            if let Some(fields) = detail.as_object_mut() {
                fields.remove("spans");
                fields.remove("trace_context");
            }
        }
    }
    pub fn refresh_trace(&mut self) {
        self.refresh_trace = !self.historical
            && self.detail.as_ref().is_some_and(|d| {
                items(d, "request_headers")
                    .iter()
                    .any(|header| header[0] == "traceparent")
            });
    }
    pub fn requested(&self) -> Option<u64> {
        self.selected.filter(|_| !self.historical).filter(|_| {
            self.refresh_trace || !self.detail.as_ref().is_some_and(|d| d["complete"] == true)
        })
    }
    pub fn receive(&mut self, id: u64, detail: Value) -> bool {
        if self.historical || self.selected != Some(id) || detail["id"] != id {
            return false;
        }
        let refresh = std::mem::take(&mut self.refresh_trace);
        if self.detail.as_ref() == Some(&detail) {
            return refresh;
        }
        if tcp(&detail) || tls(&detail) {
            self.tab = inspector::Tab::Overview;
        }
        if self
            .detail
            .as_ref()
            .and_then(|prev| inspector::formatted_body(self.tab, prev))
            != inspector::formatted_body(self.tab, &detail)
        {
            self.body_view.update(&detail, self.tab);
        }
        if self.tab == inspector::Tab::Compare {
            self.comparison.update(self.pinned.as_ref(), Some(&detail));
        }
        self.detail = Some(detail);
        true
    }
    pub fn clear(&mut self) {
        self.close();
        self.pinned = None;
        self.frozen = false;
        self.displayed = Default::default();
        self.pause();
    }
    fn unpin(&mut self) {
        self.pinned = None;
        self.comparison = Default::default();
        if self.tab == inspector::Tab::Compare {
            self.tab = inspector::Tab::Overview;
        }
    }
    fn reveal_pinned(&mut self) {
        let Some(detail) = self.pinned.clone() else {
            return;
        };
        self.close();
        self.selected = detail["id"].as_u64();
        self.detail = Some(detail);
    }
    fn motion_time(&self) -> Instant {
        #[cfg(test)]
        if let Some(time) = self.frame_time {
            return time;
        }
        Instant::now()
    }

    pub fn reconcile(&mut self, previous: &Value, snapshot: &Value, animate: bool) {
        let events = items(snapshot, "events");
        if let Some(id) = self.selected
            && !self.historical
            && !events.iter().any(|e| e["id"] == id)
        {
            if self.detail.as_ref().is_none_or(|d| d["complete"] != true)
                && let Some(detail) = self.displayed.detail(id).or_else(|| {
                    items(previous, "events")
                        .iter()
                        .find(|e| (tcp(e) || tls(e)) && e["id"] == id)
                        .cloned()
                })
            {
                self.receive(id, detail);
            }
            self.historical = true;
        }
        let newest = events.first().and_then(|e| e["id"].as_u64()).unwrap_or(0);
        if self.frozen || !animate || self.expanded {
            self.flights.clear();
            self.last_id = Some(newest);
            return;
        }
        let now = self.motion_time();
        self.flights.retain(|flight| flight.start + FLIGHT > now);
        for flight in &mut self.flights {
            if flight.kind == FlightKind::Pending
                && let Some(event) = events.iter().find(|event| event["id"] == flight.id)
            {
                flight.kind = FlightKind::from_event(event);
            }
        }
        let Some(previous) = self.last_id.replace(newest) else {
            return;
        };
        // Keep in-flight markers alive through history rollover. Bursts share one marker per route per snapshot.
        for event in events {
            let Some(id) = event["id"].as_u64() else {
                continue;
            };
            if id <= previous || self.flights.len() >= MAX_FLIGHTS {
                break;
            }
            let (from, to) = (string(event, "from"), string(event, "to"));
            if from.is_empty() || to.is_empty() || from == to {
                continue;
            }
            let mut active = self.flights.iter().filter(|v| v.from == from && v.to == to);
            let mut start = now;
            let mut count = 0;
            for current in &mut active {
                count += 1;
                if current.start >= now {
                    count = PER_ROUTE;
                    break;
                }
                start = start.max(current.start + FLIGHT / PER_ROUTE as u32);
            }
            if count < PER_ROUTE {
                self.flights.push(Flight {
                    id,
                    kind: FlightKind::from_event(event),
                    from: from.into(),
                    to: to.into(),
                    start,
                    delay: start - now,
                });
            }
        }
    }
    fn accepts_scope(&self, e: &Value, services: &Value) -> bool {
        let belongs = |id: &str, source: bool| {
            let (endpoint, project, alias) = if source {
                ("from", "source_project", "source_name")
            } else {
                ("to", "target_project", "target_name")
            };
            if let Some(raw) = id.strip_prefix("service:") {
                return items(services, "instances")
                    .iter()
                    .find(|v| v["id"] == raw)
                    .and_then(|v| v["name"].as_str())
                    .is_some_and(|name| {
                        e[project] == name || (string(e, project).is_empty() && e[alias] == name)
                    });
            }
            e[endpoint] == id || e[project] == id
        };
        match &self.selection {
            Selection::Node(id) if id.starts_with("service:") => {
                belongs(id, true) || belongs(id, false)
            }
            Selection::Edge(a, b) => belongs(a, true) && belongs(b, false),
            _ => self.selection.accepts(e),
        }
    }
    fn matches(
        &self,
        e: &Value,
        snapshot: &Value,
        services: &Value,
        filter: Filter,
        needle: &str,
    ) -> bool {
        filter.accepts(e) && self.accepts_scope(e, services) && query::matches(e, snapshot, needle)
    }
    fn clock(&self, e: &Value) -> String {
        let Some(at) = e["at"].as_i64() else {
            return "—".into();
        };
        let Ok(dt) = OffsetDateTime::from_unix_timestamp(at / 1000) else {
            return "—".into();
        };
        let (h, m, s) = dt.to_offset(self.offset).to_hms();
        format!("{h:02}:{m:02}:{s:02}")
    }
}

fn string<'a>(v: &'a Value, k: &str) -> &'a str {
    v[k].as_str().unwrap_or("")
}
fn items<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v[k].as_array().map_or(&[], Vec::as_slice)
}
fn name<'a>(snapshot: &'a Value, id: &'a str) -> &'a str {
    if let Some(host) = id.strip_prefix("unrouted:") {
        return host;
    }
    items(snapshot, "projects")
        .iter()
        .chain(items(snapshot, "containers"))
        .find(|v| v["id"] == id)
        .map(crate::projects::display_name)
        .filter(|title| !title.is_empty())
        .unwrap_or(id)
}
fn failure_stage(s: &State, event: &Value) -> Option<&'static str> {
    match event["proxy_error"].as_str()? {
        "unknown_site" => Some(s.tr("Unregistered site", "미등록 사이트", "未登録のサイト")),
        "start_failed" => Some(s.tr(
            "Site could not start",
            "사이트 시작 실패",
            "サイトの起動に失敗",
        )),
        "upstream_unreachable" => Some(s.tr(
            "Upstream connection failed",
            "서버 연결 실패",
            "サーバー接続に失敗",
        )),
        "tls_name_mismatch" => Some(s.tr(
            "TLS destination mismatch",
            "TLS 연결 주소와 요청 호스트 불일치",
            "TLS 接続先とリクエスト先の不一致",
        )),
        "tls_handshake" => Some(s.tr("TLS handshake failed", "TLS 연결 실패", "TLS 接続失敗")),
        _ => None,
    }
}

fn tls(e: &Value) -> bool {
    e["kind"] == "tls"
}
fn tcp(e: &Value) -> bool {
    e["kind"] == "tcp"
}
fn endpoint<'a>(e: &'a Value, source: bool, snapshot: &'a Value) -> &'a str {
    let caption = string(e, if source { "source_name" } else { "target_name" });
    if !caption.is_empty() {
        caption
    } else {
        name(snapshot, string(e, if source { "from" } else { "to" }))
    }
}
fn byte_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else if bytes < 1_048_576 {
        format!("{:.1} KiB", bytes as f32 / 1024.)
    } else {
        format!("{:.1} MiB", bytes as f32 / 1_048_576.)
    }
}

fn prompt(s: &State, p: Palette, mode: &Prompt) -> El {
    let capture = *mode == Prompt::Capture;
    let message = if capture {
        s.tr("Keep JSON and form bodies up to 16 KiB in memory? Masking may miss private content.","JSON·폼 본문을 최대 16 KiB까지 메모리에 보관할까요? 가려지지 않은 개인정보가 남을 수 있습니다.","JSON とフォームの本文を最大 16 KiB までメモリに保存しますか？マスクされない個人情報が含まれる場合があります。")
    } else {
        s.tr(
            "Clear all local request history?",
            "로컬 요청 기록을 모두 지울까요?",
            "ローカルのリクエスト履歴をすべて消去しますか？",
        )
    };
    control_row()
        .key("history-confirm")
        .w_full()
        .px(14.)
        .py(10.)
        .gap(10.)
        .fill(p.orange.alpha(0.09))
        .child(
            rune::text(message)
                .font(rune::TextStyle::new(12.5, 500.))
                .color(p.ink)
                .grow(1.)
                .shrink()
                .min_w(0.)
                .wrap(),
        )
        .child(button(
            "prompt-cancel",
            s.tr("Cancel", "취소", "キャンセル"),
            p,
            |s| s.traffic.prompt = None,
        ))
        .child(primary(
            "prompt-confirm",
            if capture {
                s.tr("Enable", "활성화", "有効にする")
            } else {
                s.tr("Clear", "지우기", "消去")
            },
            p,
            move |s| {
                s.traffic.prompt = None;
                if capture {
                    s.request("capture", json!({"enabled":true}));
                } else {
                    s.request("clear", json!({}));
                }
            },
        ))
}

fn filter_at(index: usize) -> Filter {
    match index {
        1 => Filter::Http,
        2 => Filter::Database,
        3 => Filter::Tcp,
        4 => Filter::Errors,
        5 => Filter::Pending,
        10 => Filter::Slow,
        6..=9 => Filter::Code((index - 4) as u64),
        _ => Filter::All,
    }
}

fn filters(s: &State, p: Palette, w: f32, advanced: bool) -> El {
    let mut bar = control_row()
        .key(if advanced {
            "response-filters"
        } else {
            "request-filters"
        })
        .min_w(0.)
        .h(27.)
        .gap(1.)
        .scroll_x();
    let t = &s.traffic;
    let tight = w < 515.;
    let labels = [
        s.tr("All", "전체", "すべて"),
        if items(&s.snapshot, "events").iter().any(tls) {
            "HTTP · TLS"
        } else if tight {
            "HTTP"
        } else {
            s.tr("HTTP requests", "HTTP 요청", "HTTP リクエスト")
        },
        if tight {
            "DB"
        } else {
            s.tr("DB · Redis · Queue", "DB·Redis·큐", "DB・Redis・キュー")
        },
        if tight {
            s.tr("Other", "기타", "その他")
        } else {
            s.tr("Other connections", "기타 연결", "その他の接続")
        },
        if tight {
            s.tr("Errors", "실패", "失敗")
        } else {
            s.tr("Failed", "실패한 요청", "失敗したリクエスト")
        },
        s.tr("Pending", "진행 중", "処理中"),
        "2xx",
        "3xx",
        "4xx",
        "5xx",
        if tight {
            s.tr("Slow", "느림", "低速")
        } else {
            s.tr("Slow ≥500 ms", "느림 ≥500 ms", "低速 ≥500 ms")
        },
    ];
    for (index, title) in labels
        .into_iter()
        .enumerate()
        .filter(|(i, _)| (5..=9).contains(i) == advanced)
    {
        let selected = index == s.layout.filter;
        let filter = filter_at(index);
        let count = items(&s.snapshot, "events")
            .iter()
            .filter(|e| t.accepts_scope(e, s.services.data()) && filter.accepts(e))
            .count();
        let ink = if selected { p.accent } else { p.ink };
        let tint = if index == 4 && count > 0 {
            p.red
        } else {
            p.muted
        };
        let mut chip = control_row()
            .key(format!("traffic-filter-{index}"))
            .role("button")
            .label(format!("{title} {count}"))
            .focusable(true)
            .checked(selected)
            .gap(4.)
            .px(if tight { 5. } else { 8. })
            .h(25.)
            .center()
            .radius(5.)
            .fill(if selected { p.soft } else { p.card })
            .hover(p.hover)
            .child(if selected {
                bold(title, 12., ink)
            } else {
                label(title, 12., ink)
            });
        if !tight || count > 0 || selected {
            chip = chip.child(label(count.to_string(), 11., tint));
        }
        if tight && filter == Filter::Slow {
            chip = chip.help(s.tr("At least 500 ms", "500ms 이상", "500ms 以上"));
        }
        bar = bar.child(chip.on_press(move |s: &mut State, tx: &mut Tx| {
            s.layout.filter = if advanced && selected { 0 } else { index };
            s.traffic.page = 0;
            s.save_layout();
            tx.scroll_to("request-list", 0., 0.);
            tx.instant();
        }));
    }
    bar
}
fn caption(s: &State, id: &str) -> String {
    if let Some(key) = id.strip_prefix("service:")
        && let Some(v) = items(s.services.data(), "instances")
            .iter()
            .find(|v| v["id"] == key)
    {
        return string(v, "name").to_owned();
    }
    match id {
        "Browser" => s.tr("Browser", "브라우저", "ブラウザ").into(),
        "Client" => s
            .tr("Local client", "로컬 프로그램", "ローカルクライアント")
            .into(),
        _ => name(&s.snapshot, id).to_owned(),
    }
}
fn group_title(s: &State, p: Palette, w: f32) -> El {
    let t = &s.traffic;
    let narrow = w < 430.;
    let inline = w >= 1040. && !t.has_selection() && s.layout.font_size <= 15;
    let mut top = control_row()
        .key("request-tools")
        .px(if narrow { 6. } else { 13. })
        .h(39.)
        .gap(if narrow { 2. } else { 5. })
        .child(bold(s.tr("Requests", "요청", "リクエスト"), 13., p.ink));
    if inline {
        top = top.child(filters(s, p, w, false).grow(1.));
    } else if t.has_selection() {
        let title = match &t.selection {
            Selection::Node(id) => {
                let title = caption(s, id);
                if let Some(project) = crate::projects::lookup(s, id)
                    && let Some(branch) = project["branch"].as_str().filter(|v| !v.is_empty())
                {
                    format!("{title} / {branch}")
                } else {
                    title
                }
            }
            Selection::Edge(a, b) => format!("{} → {}", caption(s, a), caption(s, b)),
            Selection::All => String::new(),
        };
        top = top
            .child(label(title, 12., p.muted).grow(1.).min_w(0.))
            .child(tool(
                "reset-target",
                "close",
                s.tr("All sites", "전체 사이트 보기", "すべてのサイトを表示"),
                p,
                |s| s.traffic.set_node(None),
            ));
    } else {
        top = top.child(spacer());
    }
    let active = s.snapshot["capture"] == true;
    let mut top = top
        .child(tool(
            "toggle-search",
            "search",
            s.tr("Search requests", "요청 검색", "リクエストを検索"),
            if t.searching || (5..=9).contains(&s.layout.filter) {
                Palette { ink: p.accent, ..p }
            } else {
                p
            },
            |s| {
                s.traffic.searching = !s.traffic.searching;
                if s.traffic.searching {
                    s.next_focus = Some("traffic-search");
                } else {
                    s.traffic.search = TextEdit::default();
                    if (5..=9).contains(&s.layout.filter) {
                        s.layout.filter = 0;
                        s.save_layout();
                    }
                }
                s.traffic.page = 0;
            },
        ))
        .child(
            tool(
                "capture",
                "capture",
                if active {
                    s.tr(
                        "Turn off body capture",
                        "본문 기록 끄기",
                        "本文の記録を停止",
                    )
                } else {
                    s.tr(
                        "Capture request and response bodies",
                        "본문 기록 켜기",
                        "本文を記録",
                    )
                },
                Palette {
                    ink: if active { p.red } else { p.muted },
                    ..p
                },
                |s| {
                    if s.snapshot["capture"] == true {
                        s.request("capture", json!({"enabled":false}));
                    } else {
                        s.traffic.prompt = Some(Prompt::Capture);
                    }
                },
            )
            .fill(if active { p.red.alpha(0.08) } else { p.card }),
        )
        .child(tool(
            "history-maximize",
            if t.expanded { "restore" } else { "expand" },
            s.tr("Expand or restore", "크게 보기 또는 복원", "拡大・元に戻す"),
            p,
            |s| {
                if s.traffic.expanded {
                    s.show_traffic()
                } else {
                    s.show_requests()
                }
            },
        ))
        .child(tool(
            "clear",
            "trash",
            s.tr("Clear history", "기록 비우기", "履歴を消去"),
            p,
            |s| s.traffic.prompt = Some(Prompt::Clear),
        ));
    if w < 245. {
        top = top.clip_soft(0.);
    }
    let mut header = col().w(w).child(top);
    if !inline {
        header = header.child(filters(s, p, w, false).w(w).px(8.));
    }
    if let Some(pinned) = &t.pinned {
        let caption = format!(
            "{} · {} {}",
            s.tr("Pinned", "고정", "固定"),
            string(pinned, "method"),
            string(pinned, "path")
        );
        header = header.child(
            control_row()
                .key("pinned-summary")
                .px(9.)
                .h(32.)
                .gap(4.)
                .fill(p.soft)
                .child(
                    control_row()
                        .key("reveal-pin")
                        .role("button")
                        .label(caption.clone())
                        .focusable(true)
                        .min_w(0.)
                        .grow(1.)
                        .h(30.)
                        .child(label(caption, 12., p.accent).min_w(0.))
                        .on_press(|s: &mut State, tx: &mut Tx| {
                            s.traffic.reveal_pinned();
                            s.traffic.historical = !items(&s.snapshot, "events")
                                .iter()
                                .any(|e| e["id"].as_u64() == s.traffic.selected);
                            s.finish_action(tx);
                        }),
                )
                .child(tool(
                    "clear-pin",
                    "close",
                    s.tr("Unpin", "고정 해제", "固定解除"),
                    p,
                    |s| s.traffic.unpin(),
                )),
        );
    }
    if t.searching || (5..=9).contains(&s.layout.filter) {
        let mut search = control_row()
            .key("history-search")
            .w_full()
            .gap(7.)
            .px(9.)
            .h(37.)
            .child(
                field(
                    "traffic-search",
                    &t.search,
                    s.tr(
                        "Search · host:api  status:5xx",
                        "요청 검색 · host:api  status:5xx",
                        "検索 · host:api  status:5xx",
                    ),
                    p,
                    |s| &mut s.traffic.search,
                )
                .min_w(90.)
                .w(0.)
                .grow(1.),
            );
        if w >= 460. {
            search = search.child(filters(s, p, w, true).w((w * 0.57).min(354.)));
        }
        header = header.child(search);
        if w < 460. {
            header = header.child(filters(s, p, w, true).w(w).px(8.));
        }
    }
    header
}
fn party(s: &State, e: &Value, source: bool, p: Palette, w: f32) -> El {
    let key = if source { "from" } else { "to" };
    let id = string(e, key);
    let display = if matches!(id, "Browser" | "Client") {
        caption(s, id)
    } else if id.starts_with("unrouted:") {
        s.tr("Unregistered", "미등록 사이트", "未登録のサイト")
            .into()
    } else {
        endpoint(e, source, &s.snapshot).into()
    };
    let host = string(e, "request_host");
    let destination = !source && !host.is_empty();
    let info = match id {
        _ if destination => host,
        "Browser" => "HTTP",
        "Client" => s.tr("Local", "로컬", "ローカル"),
        _ if tcp(e) => string(
            e,
            if source {
                "source_project"
            } else {
                "target_project"
            },
        ),
        _ => items(&s.snapshot, "projects")
            .iter()
            .find(|v| v["id"] == id)
            .map_or("", |v| string(v, "branch")),
    };
    let sub = if tcp(e) {
        name(&s.snapshot, info)
    } else {
        info
    };
    let mut block = col()
        .w(w)
        .gap(if s.layout.dense { 0. } else { 2. })
        .child(bold(&display, 12., p.ink));
    if destination {
        let ink = if Filter::Errors.accepts(e) {
            p.red
        } else {
            p.muted
        };
        block = block.child(
            label(host, 11., ink)
                .truncate_middle()
                .help(host.to_owned()),
        );
    } else if !sub.is_empty() && sub != display && sub.len() < 48 {
        block = block.child(label(sub, 11., p.muted));
    }
    block
}
fn feed(s: &State, p: Palette, w: f32) -> El {
    let t = &s.traffic;
    let needle = t.search.text.trim().to_lowercase();
    let events = items(&s.snapshot, "events")
        .iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let id = e["id"].as_u64()?;
            t.matches(
                e,
                &s.snapshot,
                s.services.data(),
                filter_at(s.layout.filter),
                &needle,
            )
            .then_some((i, id))
        })
        .collect::<Vec<_>>();
    let limit = ((t.visible_page() + 1) * s.layout.row_count.max(1)).min(events.len());
    let mut list = col()
        .key("request-list")
        .grow(1.)
        .min_h(0.)
        .w_full()
        .scroll(ScrollSpec::default());
    let both = w >= 585.;
    let time = w >= 410.;
    let method = w >= 330.;
    let duration = w >= 465.;
    let show_size = w >= 790.;
    let party_width = if w < 610. {
        83.
    } else if w < 790. {
        111.
    } else {
        (w * 0.175).min(242.)
    };
    let status_width = if w >= 605. { 48. } else { 42. };
    let gap = if w < 660. { 6. } else { 10. };
    let padding = if w < 660. { 8. } else { 13. };
    let mut heading = control_row()
        .w_full()
        .h(27.)
        .px(padding)
        .gap(gap)
        .fill(p.bg);
    let head = |value: &str, sz: f32| bold(value, 11., p.muted).w(sz);
    heading = heading.child(head(s.tr("Status", "상태", "状態"), status_width));
    if time {
        heading = heading.child(head(s.tr("Time", "시각", "時刻"), 62.));
    }
    if both {
        heading = heading
            .child(head(s.tr("From", "보낸 쪽", "送信元"), party_width))
            .child(head(s.tr("To", "받은 쪽", "宛先"), party_width));
    }
    if method {
        heading = heading.child(head(s.tr("Method", "메서드", "メソッド"), 59.));
    }
    heading = heading.child(
        bold(
            s.tr("Path / Protocol", "경로 / 프로토콜", "パス / プロトコル"),
            11.,
            p.muted,
        )
        .w(0.)
        .grow(1.),
    );
    if duration {
        heading = heading.child(head(s.tr("Duration", "시간", "所要時間"), 57.));
    }
    if show_size {
        heading = heading.child(head(s.tr("Size", "크기", "サイズ"), 64.));
    }
    if events.is_empty() {
        list = list.child(col().center().h(70.).child(label(
            s.tr(
                "No matching requests",
                "표시할 요청이 없습니다.",
                "該当するリクエストはありません。",
            ),
            12.,
            p.muted,
        )));
    }
    let line_height =
        if s.layout.dense { 34. } else { 43. } + s.layout.font_size.saturating_sub(13) as f32 * 2.5;
    if limit > 0 {
        let has_older = limit < events.len();
        let render_row = move |s: &State, i: usize| {
            if i == limit {
                return col().h(line_height + 1.).child(button(
                    "load-older",
                    s.tr(
                        "Show older requests",
                        "지난 기록 더 보기",
                        "以前の履歴を表示",
                    ),
                    p,
                    |s| s.traffic.show_page(s.traffic.visible_page() + 1),
                ));
            }
            let (index, id) = events[i];
            let Some(e) = items(&s.snapshot, "events")
                .get(index)
                .filter(|e| e["id"] == id)
            else {
                return el();
            };
            let t = &s.traffic;
            let direct = tcp(e);
            let status = e["status"].as_u64();
            let tint = match status {
                _ if tls(e) => p.red,
                Some(400..) => p.red,
                Some(200..=299) => p.green,
                Some(_) => p.orange,
                None if direct => p.accent,
                _ => p.muted,
            };
            let path = if tls(e) {
                s.tr("TLS handshake failed", "TLS 연결 실패", "TLS 接続失敗")
                    .to_owned()
            } else if direct {
                format!("{} :{}", string(e, "protocol"), e["port"])
            } else {
                format!("{} {}", string(e, "method"), string(e, "path"))
            };
            let selected = t.selected == Some(id);
            let badge = if tls(e) {
                "TLS".into()
            } else if direct {
                "TCP".into()
            } else {
                status.map(|n| n.to_string()).unwrap_or_else(|| "…".into())
            };
            let host = string(e, "request_host");
            let to = endpoint(e, false, &s.snapshot);
            let info = if !host.is_empty() && to != host {
                format!("{} → {to} · {host}  {path}", endpoint(e, true, &s.snapshot))
            } else {
                format!("{} → {to}  {path}", endpoint(e, true, &s.snapshot))
            };
            let mut line = control_row()
                .key(format!("request-{id}"))
                .role("button")
                .label(info.clone())
                .help(info)
                .focusable(true)
                .w_full()
                .h(line_height)
                .px(padding)
                .gap(gap)
                .hover(p.hover)
                .fill(if selected { p.soft } else { p.card })
                .on_pressing_change(|s: &mut State, pressing, tx| {
                    s.traffic.pressing = pressing;
                    if !pressing
                        && !s.traffic.frozen
                        && let Some(client) = &s.client
                    {
                        client.refresh();
                    }
                    tx.instant();
                })
                .on_press(move |s: &mut State, tx: &mut Tx| {
                    tx.instant();
                    if !s.traffic.ready() {
                        return;
                    }
                    s.traffic.open(id);
                    tx.focus(format!("request-{id}"), false);
                    s.sync_interest();
                })
                .child(
                    control_row().w(status_width).child(
                        control_row()
                            .size(37., 20.)
                            .center()
                            .fill(tint.alpha(0.11))
                            .radius(5.)
                            .child(bold(badge, 11.5, tint)),
                    ),
                );
            if time {
                line = line.child(label(t.clock(e), 11.5, p.muted).w(62.));
            }
            if both {
                line = line.child(party(s, e, true, p, party_width)).child(party(
                    s,
                    e,
                    false,
                    p,
                    party_width,
                ));
            }
            if method {
                let verb = if tls(e) { "—" } else { string(e, "method") };
                let color = match verb {
                    "GET" => p.green,
                    "DELETE" => p.red,
                    "PUT" | "PATCH" => p.orange,
                    _ => p.accent,
                };
                line = line.child(mono(verb, 11.5, color).w(59.));
            }
            let visible_path = if method && !direct && !tls(e) {
                string(e, "path")
            } else {
                &path
            };
            let path_text = mono(visible_path, 11.7, p.ink);
            let cell = if !both && !host.is_empty() {
                let ink = if Filter::Errors.accepts(e) {
                    p.red
                } else {
                    p.muted
                };
                col()
                    .child(path_text)
                    .child(label(host, 11., ink).truncate_middle())
            } else {
                path_text
            };
            line = line.child(cell.w(0.).grow(1.).min_w(0.));
            if duration {
                line = line.child(
                    label(
                        e["duration_ms"]
                            .as_u64()
                            .map(|v| {
                                if v >= 1000 {
                                    format!("{:.2} s", v as f64 / 1000.)
                                } else {
                                    format!("{v} ms")
                                }
                            })
                            .unwrap_or_else(|| "—".into()),
                        11.5,
                        if Filter::Slow.accepts(e) {
                            p.orange
                        } else {
                            p.muted
                        },
                    )
                    .w(57.),
                );
            }
            if show_size {
                line = line.child(
                    label(
                        e["response_bytes"]
                            .as_u64()
                            .map(byte_size)
                            .unwrap_or_else(|| "—".into()),
                        11.,
                        p.muted,
                    )
                    .w(64.),
                );
            }
            col()
                .w_full()
                .h(line_height + 1.)
                .child(line)
                .child(el().h(1.).fill(p.line.alpha(0.6)))
        };
        list = list.child(
            col()
                .w_full()
                .key("request-rows")
                .growth(rune::GrowthSpec::default())
                // Anchor scrolling by position so a new request stays at the top. The inner button is keyed by request ID.
                .virtual_rows(
                    limit + usize::from(has_older),
                    line_height + 1.,
                    |_: &State, i| format!("event-row-{i}").into(),
                    render_row,
                )
                .virtual_overscan(0.5, 0.2)
                .virtual_fill(rune::VirtualFill::Eager),
        );
    }
    col()
        .key("requests")
        .w(w)
        .min_w(0.)
        .min_h(0.)
        .h_full()
        .clip_soft(0.)
        .fill(p.card)
        .child(group_title(s, p, w))
        .child(heading)
        .child(list)
}
pub(crate) fn view(s: &State, p: Palette, width: f32, height: f32, animate: bool) -> El {
    let inspect = s.traffic.has_request() || s.traffic.node().is_some();
    let inspector_w = s
        .layout
        .detail_width
        .clamp(249., (width - 229.).min(width * 0.53).max(249.));
    let prompt_h = if s.traffic.prompt.is_some() {
        if width < 670. { 83. } else { 54. }
    } else {
        0.
    };
    let requests_h = if s.traffic.expanded {
        height - 9.
    } else if s.layout.requests_height <= 0. {
        height * 0.61
    } else {
        s.layout.requests_height
    }
    .clamp(155., (height - 155. - prompt_h).max(155.));
    let graph_h = (height - requests_h - 8. - prompt_h).max(0.);
    let mut panel = col()
        .key("traffic-content")
        .w(width)
        .h(height)
        .clip_soft(0.);
    if !s.traffic.expanded {
        let splitter = col()
            .key("graph-divider")
            .h(8.)
            .w_full()
            .center()
            .fill(p.bg)
            .hover(p.soft)
            .focusable(true)
            .child(el().w(37.).h(3.).radius(2.).fill(p.muted.alpha(0.45)))
            .on_double_press(|s: &mut State, tx: &mut Tx| {
                s.layout.requests_height = 0.;
                s.save_layout();
                tx.instant();
            })
            .on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
                tx.instant();
                if d.phase == rune::Phase::Down {
                    d.data = requests_h;
                }
                s.layout.requests_height =
                    (d.data - d.dy).clamp(155., (height - 155. - prompt_h).max(155.));
                if d.phase == rune::Phase::Up {
                    s.save_layout();
                }
            });
        panel = panel
            .child(graph::view(s, p, width, graph_h, animate))
            .child(splitter);
    }
    if let Some(mode) = &s.traffic.prompt {
        panel = panel.child(prompt(s, p, mode).h(prompt_h));
    }
    let list_width = if inspect {
        width - inspector_w - 6.
    } else {
        width
    };
    let mut lower = rune::row()
        .key("history")
        .w(width)
        .grow(1.)
        .min_h(0.)
        .fill(p.card)
        .child(feed(s, p, list_width));
    if inspect {
        lower = lower.child(
            el().key("inspector-border")
                .w(6.)
                .h_full()
                .fill(p.card)
                .hover(p.soft)
                .center()
                .focusable(true)
                .child(el().w(1.).h_full().fill(p.line))
                .child(
                    el().absolute(1., (requests_h * 0.4).max(5.))
                        .size(3., 38.)
                        .radius(2.)
                        .fill(p.muted.alpha(0.5)),
                )
                .on_double_press(|s: &mut State, tx: &mut Tx| {
                    s.layout.detail_width = crate::layout::Layout::default().detail_width;
                    s.save_layout();
                    tx.instant();
                })
                .on_drag(move |s: &mut State, d: &mut rune::Drag, tx: &mut Tx| {
                    tx.instant();
                    if d.phase == rune::Phase::Down {
                        d.data = inspector_w;
                    }
                    s.layout.detail_width =
                        (d.data - d.dx).clamp(249., (width - 229.).min(width * 0.53).max(249.));
                    if d.phase == rune::Phase::Up {
                        s.save_layout();
                    }
                }),
        );
        lower = lower.child(if s.traffic.has_request() {
            inspector::view(s, p, inspector_w).key("inspector")
        } else {
            s.node_panel(p, inspector_w)
        });
    }
    panel.child(lower)
}

pub(crate) fn on_key(s: &mut State, ev: &rune::KeyEvent, tx: &mut rune::Tx) -> bool {
    let Some(focused) = tx.focused() else {
        return false;
    };
    let Some(id) = focused
        .strip_prefix("request-")
        .and_then(|id| id.parse::<u64>().ok())
    else {
        return false;
    };
    if ev.key == rune::Key::Enter {
        s.traffic.open(id);
        s.sync_interest();
        return true;
    }
    if !matches!(ev.key, rune::Key::Up | rune::Key::Down) {
        return false;
    }
    let needle = s.traffic.search.text.trim().to_lowercase();
    let ids: Vec<u64> = items(&s.snapshot, "events")
        .iter()
        .filter(|e| {
            s.traffic.matches(
                e,
                &s.snapshot,
                s.services.data(),
                filter_at(s.layout.filter),
                &needle,
            )
        })
        .filter_map(|e| e["id"].as_u64())
        .collect();
    let Some(index) = ids.iter().position(|candidate| *candidate == id) else {
        return false;
    };
    let next = if ev.key == rune::Key::Up {
        index.saturating_sub(1)
    } else {
        (index + 1).min(ids.len() - 1)
    };
    s.traffic.show_page(
        s.traffic
            .visible_page()
            .max(next / s.layout.row_count.max(1)),
    );
    let key = format!("request-{}", ids[next]);
    tx.focus(&key, true);
    tx.scroll_into_view(&key);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separates_direct_connections_from_requests() {
        let c = json!({"kind":"tcp","protocol":"PostgreSQL","from":"web","to":"db","port":5432,"complete":true});
        assert!(Filter::Database.accepts(&c));
        assert!(!Filter::Http.accepts(&c));
        assert!(Selection::Edge("web".into(), "db".into()).accepts(&c));
        assert!(!Selection::Edge("db".into(), "web".into()).accepts(&c));
        let r = json!({"status":503,"complete":true});
        assert!(Filter::Errors.accepts(&r) && Filter::Code(5).accepts(&r));
        assert!(!Filter::Pending.accepts(&r));
    }
    #[test]
    fn tls_failures_are_not_invented_http_responses() {
        let e = json!({"kind":"tls","method":"TLS","protocol":"TLS","complete":true,"request_host":"gone.localhost","proxy_error":"tls_handshake"});
        assert!(Filter::Errors.accepts(&e));
        assert!(!Filter::Pending.accepts(&e));
        assert!(!Filter::Code(5).accepts(&e));
        assert!(query::matches(&e, &Value::Null, "type:tls host:gone"));
        assert!(!query::matches(&e, &Value::Null, "type:http"));
        assert!(!query::matches(&e, &Value::Null, "status:5xx"));
        assert!(matches!(FlightKind::from_event(&e), FlightKind::Failed));
    }

    #[test]
    fn selection_api_and_direct_categories() {
        let mut t = Traffic::default();
        t.set_node(Some("site"));
        assert_eq!(t.node(), Some("site"));
        t.set_node(Some("site"));
        assert_eq!(t.node(), Some("site"));
        t.set_edge("a", "b");
        assert!(t.has_selection());
        t.set_edge("a", "b");
        assert!(!t.has_selection());
        assert!(Filter::Database.accepts(&json!({"kind":"tcp","protocol":"Redis"})));
        assert!(Filter::Database.accepts(&json!({"kind":"tcp","protocol":"AMQP"})));
        assert!(!Filter::Errors.accepts(&json!({"kind":"tcp","status":500})));
    }
    #[test]
    fn service_scope_resolves_instance_name() {
        let mut t = Traffic::default();
        t.set_node(Some("service:42"));
        let services = json!({"instances":[{"id":"42","name":"cache"}]});
        assert!(t.accepts_scope(&json!({"target_project":"cache"}), &services));
        assert!(t.accepts_scope(&json!({"source_name":"cache"}), &services));
        assert!(!t.accepts_scope(&json!({"source_name":"other"}), &services));
        t.set_node(Some("project"));
        assert!(t.accepts_scope(&json!({"source_project":"project"}), &services));
    }
    #[test]
    fn edges_match_the_same_site_and_service_as_the_flow_diagram() {
        let services = json!({"instances":[{"name":"cache","id":"42"}]});
        let event = json!({"from":"container:cli","to":"container:redis","source_project":"api","target_project":"cache"});
        let mut traffic = Traffic::default();
        traffic.set_edge("api", "service:42");
        assert!(traffic.accepts_scope(&event, &services));
        traffic.set_edge("service:42", "api");
        assert!(!traffic.accepts_scope(&event, &services));
    }
    #[test]
    fn adjacent_requests_retain_the_active_tab_and_another_click_closes_it() {
        let mut traffic = Traffic::default();
        traffic.set_node(Some("api"));
        traffic.open(3);
        traffic.receive(3, json!({"id":3,"complete":true}));
        traffic.tab = inspector::Tab::Headers;
        traffic.open(4);
        assert!(traffic.detail.is_none());
        assert_eq!(traffic.tab, inspector::Tab::Headers);
        traffic.receive(4, json!({"id":4,"kind":"tcp","complete":true}));
        assert_eq!(traffic.tab, inspector::Tab::Overview);
        traffic.open(4);
        assert!(!traffic.has_request());
        assert_eq!(traffic.node(), Some("api"));
    }

    #[test]
    fn evicted_detail_stays_available_and_stale_detail_is_ignored() {
        let mut t = Traffic::default();
        t.open(9);
        assert!(!t.receive(8, json!({"id":8})));
        assert!(t.receive(9, json!({"id":9,"complete":true})));
        assert_eq!(t.requested(), None);
        t.reconcile(&Value::Null, &json!({"events":[{"id":11}]}), true);
        assert!(t.historical && t.detail.is_some());
        assert_eq!(t.requested(), None);
        assert!(!t.receive(9, json!({"id":9})));
        t.close();
        assert!(t.detail.is_none() && !t.historical);
    }
    #[test]
    fn evicted_incomplete_or_missing_detail_stops_polling_and_next_selection_resets() {
        for detail in [None, Some(json!({"id": 9, "complete": false}))] {
            let mut t = Traffic::default();
            t.open(9);
            if let Some(detail) = detail {
                t.receive(9, detail);
            }
            t.reconcile(&Value::Null, &json!({"events":[{"id":11}]}), true);
            assert!(t.historical);
            assert_eq!(t.requested(), None);
            assert!(!t.receive(9, json!({"id":9,"complete":true})));
            t.open(11);
            assert!(!t.historical);
            assert!(t.detail.is_none());
            assert_eq!(t.requested(), Some(11));
            assert!(t.escape());
            assert!(!t.has_request());
        }
    }

    #[test]
    fn markers_use_their_own_result_even_if_the_route_had_an_error() {
        let mut traffic = Traffic::default();
        let p = Palette::new(false);
        let now = Instant::now();
        traffic.frame_time = Some(now);
        traffic.reconcile(&Value::Null, &json!({"events":[]}), true);
        let mut first = json!({"id":1,"from":"web","to":"api","complete":false});
        traffic.reconcile(&Value::Null, &json!({"events":[first]}), true);
        assert_eq!(traffic.flights[0].kind.color(p), p.accent);
        first["complete"] = json!(true);
        first["status"] = json!(404);
        let second = json!({"id":2,"from":"web","to":"api","complete":true,"status":200});
        traffic.frame_time = Some(now + Duration::from_millis(260));
        traffic.reconcile(&Value::Null, &json!({"events":[second,first]}), true);
        assert_eq!(traffic.flights[0].kind.color(p), p.red);
        assert_eq!(traffic.flights[0].start, now);
        assert_eq!(traffic.flights[1].kind.color(p), p.accent);
        assert_eq!(
            FlightKind::from_event(&json!({"kind":"tcp"})).color(p),
            p.green
        );
        assert_eq!(
            FlightKind::from_event(&json!({"complete":true,"duration_ms":500})).color(p),
            p.orange
        );
    }

    #[test]
    fn motion_limits_bursts_without_interrupting_older_markers() {
        let mut t = Traffic::default();
        t.reconcile(&Value::Null, &json!({"events":[]}), true);
        let burst = |n: u64| json!({"events":(n..n+300).rev().map(|id|json!({"id":id,"from":"web","to":"api"})).collect::<Vec<_>>()});
        t.reconcile(&Value::Null, &burst(1), true);
        assert_eq!(t.flights.len(), 1);
        t.reconcile(&Value::Null, &burst(301), true);
        assert_eq!(t.flights[0].id, 300);
        assert!(t.flights.len() <= PER_ROUTE);
        let many = json!({"events":(601..901).rev().map(|id|json!({"id":id,"from":"client","to":id.to_string()})).collect::<Vec<_>>()});
        t.reconcile(&Value::Null, &many, true);
        assert_eq!(t.flights.len(), MAX_FLIGHTS);
        t.reconcile(&Value::Null, &burst(1000), false);
        assert!(t.flights.is_empty());
        t.reconcile(&Value::Null, &burst(1000), true);
        assert!(t.flights.is_empty());
        t.expanded = true;
        t.reconcile(&Value::Null, &burst(1400), true);
        assert!(t.flights.is_empty());
    }
}
