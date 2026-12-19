mod graph;
mod inspector;

use crate::{State, design::*};
use rune::{El, ScrollSpec, TextEdit, Tx, col, el, row, spacer};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};
use time::{OffsetDateTime, UtcOffset};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Http,
    Tcp,
    Database,
    Errors,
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
            Self::Errors => !tcp(event) && status >= 400,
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

pub(crate) struct Traffic {
    search: TextEdit,
    selection: Selection,
    selected: Option<u64>,
    detail: Option<Value>,
    tab: inspector::Tab,
    prompt: Option<Prompt>,
    offset: UtcOffset,
    zoom: f32,
    pan: [f32; 2],
    pub(super) follow_selection: bool,
    page: usize,
    last_id: Option<u64>,
    flights: BTreeMap<u64, Instant>,
    expanded: bool,
    searching: bool,
}

impl Default for Traffic {
    fn default() -> Self {
        Self {
            search: TextEdit::new(""),
            selection: Selection::All,
            selected: None,
            detail: None,
            tab: Default::default(),
            prompt: None,
            offset: UtcOffset::current_local_offset().unwrap_or(UtcOffset::UTC),
            zoom: 0.,
            pan: [0., 0.],
            follow_selection: false,
            page: 0,
            last_id: None,
            flights: BTreeMap::new(),
            expanded: false,
            searching: false,
        }
    }
}

impl Traffic {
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
    pub fn pause(&mut self) {
        self.flights.clear();
        self.last_id = None;
    }
    pub fn close(&mut self) {
        self.selected = None;
        self.detail = None;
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
        self.selected = Some(id);
    }
    pub fn requested(&self) -> Option<u64> {
        self.selected
            .filter(|_| !self.detail.as_ref().is_some_and(|d| d["complete"] == true))
    }
    pub fn receive(&mut self, id: u64, detail: Value) -> bool {
        if self.selected != Some(id) || detail["id"] != id || self.detail.as_ref() == Some(&detail)
        {
            return false;
        }
        if tcp(&detail) {
            self.tab = inspector::Tab::Overview;
        }
        self.detail = Some(detail);
        true
    }
    pub fn reconcile(&mut self, snapshot: &Value) {
        let events = items(snapshot, "events");
        if let Some(id) = self.selected
            && !events.iter().any(|e| e["id"] == id)
        {
            self.close();
        }
        let newest = events.first().and_then(|e| e["id"].as_u64()).unwrap_or(0);
        let now = Instant::now();
        let oldest = events.last().and_then(|e| e["id"].as_u64()).unwrap_or(0);
        self.flights
            .retain(|id, end| *id >= oldest && *id <= newest && *end > now);
        if let Some(previous) = self.last_id.replace(newest) {
            for id in events
                .iter()
                .filter_map(|e| e["id"].as_u64())
                .take_while(|id| *id > previous)
            {
                self.flights.insert(id, now + FLIGHT);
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
        filter.accepts(e)
            && self.accepts_scope(e, services)
            && (needle.is_empty()
                || ["method", "path", "protocol", "source_name", "target_name"]
                    .iter()
                    .any(|k| string(e, k).to_lowercase().contains(needle))
                || ["status", "port"].iter().any(|k| {
                    e[k].as_u64()
                        .is_some_and(|v| v.to_string().contains(needle))
                })
                || ["from", "to"]
                    .iter()
                    .any(|k| name(snapshot, string(e, k)).to_lowercase().contains(needle)))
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
    items(snapshot, "projects")
        .iter()
        .chain(items(snapshot, "containers"))
        .find(|v| v["id"] == id)
        .map(crate::projects::display_name)
        .filter(|title| !title.is_empty())
        .unwrap_or(id)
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
    row()
        .key("history-confirm")
        .w_full()
        .center_y()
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
        6..=9 => Filter::Code((index - 4) as u64),
        _ => Filter::All,
    }
}

fn filters(s: &State, p: Palette, w: f32, advanced: bool) -> El {
    let mut bar = row()
        .key(if advanced {
            "response-filters"
        } else {
            "request-filters"
        })
        .min_w(0.)
        .h(27.)
        .gap(1.)
        .center_y()
        .scroll_x();
    let t = &s.traffic;
    let tight = w < 515.;
    let labels = [
        s.tr("All", "전체", "すべて"),
        if tight {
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
    ];
    for (index, title) in labels
        .into_iter()
        .enumerate()
        .filter(|(i, _)| (*i >= 5) == advanced)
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
        let mut chip = row()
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
    let inline = w >= 880. && !t.has_selection() && s.layout.font_size <= 15;
    let mut top = row()
        .key("request-tools")
        .px(if narrow { 6. } else { 13. })
        .h(39.)
        .center_y()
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
            if t.searching || s.layout.filter >= 5 {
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
                    if s.layout.filter >= 5 {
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
            |s| s.traffic.expanded = !s.traffic.expanded,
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
    if t.searching || s.layout.filter >= 5 {
        let mut search = row()
            .key("history-search")
            .w_full()
            .gap(7.)
            .center_y()
            .px(9.)
            .h(37.)
            .child(
                field(
                    "traffic-search",
                    &t.search,
                    s.tr("Path or service", "경로 또는 서비스", "パスまたはサービス"),
                    p,
                    |s| {
                        s.traffic.page = 0;
                        &mut s.traffic.search
                    },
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
    } else {
        endpoint(e, source, &s.snapshot).into()
    };
    let info = match id {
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
    if !sub.is_empty() && sub != display && sub.len() < 48 {
        block = block.child(label(sub, 11., p.muted));
    }
    block
}
fn feed(s: &State, p: Palette, w: f32) -> El {
    let t = &s.traffic;
    let needle = t.search.text.trim().to_lowercase();
    let events: Vec<_> = items(&s.snapshot, "events")
        .iter()
        .filter(|e| {
            t.matches(
                e,
                &s.snapshot,
                s.services.data(),
                filter_at(s.layout.filter),
                &needle,
            )
        })
        .collect();
    let limit = ((t.page + 1) * s.layout.row_count.max(1)).min(events.len());
    let mut list = col()
        .key("request-list")
        .grow(1.)
        .min_h(0.)
        .w_full()
        .scroll(ScrollSpec::default());
    let both = w >= 516.;
    let time = w >= 360.;
    let duration = w >= 465.;
    let show_size = w >= 710.;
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
    let mut heading = row()
        .w_full()
        .h(27.)
        .px(padding)
        .gap(gap)
        .center_y()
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
    heading = heading.child(
        bold(s.tr("Request", "요청", "リクエスト"), 11., p.muted)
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
    let line_height = match (s.layout.dense, both) {
        (true, true) => 34.,
        (true, false) => 28.,
        (false, true) => 43.,
        (false, false) => 39.,
    } + s.layout.font_size.saturating_sub(13) as f32
        * if both { 2.5 } else { 1.25 };
    for e in &events[..limit] {
        let Some(id) = e["id"].as_u64() else { continue };
        let direct = tcp(e);
        let status = e["status"].as_u64();
        let tint = match status {
            Some(400..) => p.red,
            Some(200..=299) => p.green,
            Some(_) => p.orange,
            None if direct => p.accent,
            _ => p.muted,
        };
        let path = if direct {
            format!("{} :{}", string(e, "protocol"), e["port"])
        } else {
            format!("{} {}", string(e, "method"), string(e, "path"))
        };
        let selected = t.selected == Some(id);
        let badge = if direct {
            "TCP".into()
        } else {
            status.map(|n| n.to_string()).unwrap_or_else(|| "…".into())
        };
        let info = format!(
            "{} → {}  {path}",
            endpoint(e, true, &s.snapshot),
            endpoint(e, false, &s.snapshot)
        );
        let mut line = row()
            .key(format!("request-{id}"))
            .role("button")
            .label(info.clone())
            .help(info)
            .focusable(true)
            .w_full()
            .h(line_height)
            .center_y()
            .px(padding)
            .gap(gap)
            .hover(p.hover)
            .fill(if selected { p.soft } else { p.card })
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
                row().w(status_width).child(
                    row()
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
        line = line.child(mono(path, 11.7, p.ink).w(0.).grow(1.).min_w(0.));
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
                    p.muted,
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
        list = list
            .child(line)
            .child(el().key(format!("line-{id}")).h(1.).fill(p.line.alpha(0.6)));
    }
    if limit < events.len() {
        list = list.child(button(
            "load-older",
            s.tr(
                "Show older requests",
                "지난 기록 더 보기",
                "以前の履歴を表示",
            ),
            p,
            |s| s.traffic.page += 1,
        ));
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
pub(crate) fn view(s: &State, p: Palette, width: f32, height: f32) -> El {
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
        height * 0.36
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
            .child(graph::view(s, p, width, graph_h))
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
    let mut lower = row()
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
    s.traffic.page = s.traffic.page.max(next / s.layout.row_count.max(1));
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
    fn expired_or_stale_detail_does_not_reopen() {
        let mut t = Traffic::default();
        t.open(9);
        assert!(!t.receive(8, json!({"id":8})));
        assert!(t.receive(9, json!({"id":9,"complete":true})));
        assert_eq!(t.requested(), None);
        t.reconcile(&json!({"events":[{"id":11}]}));
        assert!(t.selected.is_none() && t.detail.is_none());
        assert!(!t.receive(9, json!({"id":9})));
    }
}
