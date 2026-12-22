use super::{byte_size, endpoint, items, name, string, tcp, tls};
use crate::{State, design::*};
use rune::{El, ScrollSpec, TextEdit, TextStyle, col, text};
use serde_json::Value;
use std::collections::BTreeSet;
use url::Url;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    #[default]
    Overview,
    Headers,
    Cookies,
    Request,
    Response,
    Query,
    Timing,
    Related,
    Compare,
}

#[derive(Default)]
pub(super) struct BodyView {
    raw: bool,
    search: TextEdit,
    expanded: BTreeSet<String>,
    parsed: Option<Value>,
}

impl BodyView {
    pub(super) fn update(&mut self, detail: &Value, tab: Tab) {
        *self = Self::default();
        let Some(raw) = formatted_body(tab, detail) else {
            return;
        };
        self.parsed = serde_json::from_str(raw).ok();
        if let Some(value) = &self.parsed {
            self.expanded.insert("$".into());
            for _ in 0..2 {
                for row in json_rows(value, &self.expanded, "") {
                    if row.container && row.path.len() <= 512 {
                        self.expanded.insert(row.path);
                    }
                }
            }
        }
    }
}

fn body_search(s: &mut State) -> &mut TextEdit {
    &mut s.traffic.body_view.search
}

fn can_pin(detail: &Value) -> bool {
    !tcp(detail) && !tls(detail) && detail["complete"] == true && detail["id"].as_u64().is_some()
}

fn route(snapshot: &Value, event: &Value) -> Option<Url> {
    let project = items(snapshot, "projects")
        .iter()
        .find(|p| p["id"] == event["to"])?;
    let base = Url::parse(project["url"].as_str()?).ok()?;
    let path = event["path"].as_str()?.split(['?', '#']).next()?;
    if !path.starts_with('/')
        || path.starts_with("//")
        || path.contains('\\')
        || !crate::allowed(base.as_str())
        || base.host_str() == Some("supabase.com")
    {
        return None;
    }
    let url = base.join(path).ok()?;
    if url.origin() != base.origin() {
        return None;
    }
    Some(url)
}

fn requested_url(event: &Value) -> Option<String> {
    let scheme = event["request_scheme"].as_str()?;
    if !matches!(scheme, "http" | "https") {
        return None;
    }
    let host = event["request_host"].as_str()?;
    let path = event["path"].as_str()?.split(['?', '#']).next()?;
    if !path.starts_with('/') || path.starts_with("//") || path.contains('\\') {
        return None;
    }
    let base = Url::parse(&format!("{scheme}://{host}/")).ok()?;
    if !base.username().is_empty()
        || base.password().is_some()
        || base.host_str().is_none()
        || base.path() != "/"
        || base.query().is_some()
        || base.fragment().is_some()
    {
        return None;
    }
    let url = base.join(path).ok()?;
    (url.origin() == base.origin()).then(|| url.to_string())
}

fn curl(snapshot: &Value, event: &Value) -> Option<String> {
    let url = route(snapshot, event)?;
    if event["request_host"].is_string() && requested_url(event)?.as_str() != url.as_str() {
        return None;
    }
    let method = event["method"].as_str()?;
    if method.is_empty() || !method.bytes().all(|b| b.is_ascii_uppercase() || b == b'-') {
        return None;
    }
    let safe_url = url.as_str().replace('\'', "'\\''");
    Some(format!("curl -X '{method}' '{safe_url}'"))
}

fn wrap(value: impl Into<String>, p: Palette) -> El {
    text(value.into())
        .font(code_style(12.).lh(18.))
        .color(p.ink)
        .wrap()
        .wrap_anywhere()
        .selectable(true)
        .min_w(0.)
}
fn fact(key: &str, value: impl Into<String>, p: Palette) -> El {
    rune::row()
        .w_full()
        .gap(7.)
        .child(bold(key, 11.5, p.muted).w(82.).wrap_anywhere())
        .child(wrap(value, p).w(0.).grow(1.))
}

fn pairs(
    mut view: El,
    title: &str,
    entries: &[Value],
    filter: impl Fn(&str) -> bool,
    p: Palette,
) -> El {
    view = view.child(bold(title, 13., p.ink));
    let mut found = false;
    for pair in entries {
        if let (Some(key), Some(value)) = (pair[0].as_str(), pair[1].as_str())
            && filter(key)
        {
            view = view.child(fact(key, value, p));
            found = true;
        }
    }
    if !found {
        view = view.child(label("—", 12., p.muted));
    }
    view
}

fn tcp_details(s: &State, d: &Value, p: Palette) -> El {
    let mut list = col().gap(8.);
    for (src, title) in [
        (true, s.tr("Source", "출발지", "送信元")),
        (false, s.tr("Destination", "대상", "宛先")),
    ] {
        let project = string(
            d,
            if src {
                "source_project"
            } else {
                "target_project"
            },
        );
        let container = endpoint(d, src, &s.snapshot);
        let project_name = name(&s.snapshot, project);
        let value =
            if project_name.is_empty() || project_name == container || project_name == project {
                container.to_owned()
            } else {
                format!("{project_name} / {container}")
            };
        list = list.child(fact(title, value, p));
    }
    list.child(fact(
        s.tr("Protocol", "프로토콜", "プロトコル"),
        string(d, "protocol"),
        p,
    ))
    .child(fact(
        s.tr("Source IP", "출발 IP", "送信元 IP"),
        string(d, "source_ip"),
        p,
    ))
    .child(fact(
        s.tr("Source port", "출발 포트", "送信元ポート"),
        d["source_port"].to_string(),
        p,
    ))
    .child(fact(
        s.tr("Destination IP", "대상 IP", "宛先 IP"),
        string(d, "target_ip"),
        p,
    ))
    .child(fact(
        s.tr("Destination port", "대상 포트", "宛先ポート"),
        d["port"].to_string(),
        p,
    ))
    .child(fact(
        s.tr("Connection state", "연결 상태", "接続状態"),
        string(d, "state"),
        p,
    ))
    .child(fact(s.tr("Time", "시각", "時刻"), s.traffic.clock(d), p))
}

pub(super) fn formatted_body(tab: Tab, detail: &Value) -> Option<&str> {
    let key = match tab {
        Tab::Request => "request_body",
        Tab::Response => "response_body",
        _ => return None,
    };
    detail[key].as_str()
}

const MAX_JSON_ROWS: usize = 200;
const MAX_JSON_DEPTH: usize = 32;

struct JsonRow {
    path: String,
    pointer: String,
    value: String,
    container: bool,
    expanded: bool,
}

fn json_rows(value: &Value, expanded: &BTreeSet<String>, needle: &str) -> Vec<JsonRow> {
    fn visit(
        value: &Value,
        (path, pointer): (String, String),
        depth: usize,
        expanded: &BTreeSet<String>,
        needle: &str,
        rows: &mut Vec<JsonRow>,
        visited: &mut usize,
    ) {
        if rows.len() >= MAX_JSON_ROWS
            || *visited >= 512
            || depth > MAX_JSON_DEPTH
            || path.len() > 1024
        {
            return;
        }
        *visited += 1;
        let container = value.is_array() || value.is_object();
        let opened = expanded.contains(&path);
        let full_value = (!container).then(|| value.to_string());
        let display = match value {
            Value::Array(v) => format!("[{}]", v.len()),
            Value::Object(v) => format!("{{{}}}", v.len()),
            _ => full_value.as_ref().unwrap().chars().take(256).collect(),
        };
        if needle.is_empty()
            || path.to_lowercase().contains(needle)
            || full_value
                .as_deref()
                .unwrap_or(&display)
                .to_lowercase()
                .contains(needle)
        {
            rows.push(JsonRow {
                path: path.clone(),
                pointer: pointer.clone(),
                value: display,
                container,
                expanded: opened,
            });
        }
        if container && (opened || !needle.is_empty()) && depth < MAX_JSON_DEPTH {
            match value {
                Value::Array(values) => {
                    for (i, child) in values.iter().enumerate() {
                        if rows.len() >= MAX_JSON_ROWS || *visited >= 512 {
                            break;
                        }
                        visit(
                            child,
                            (format!("{path}[{i}]"), format!("{pointer}/{i}")),
                            depth + 1,
                            expanded,
                            needle,
                            rows,
                            visited,
                        );
                    }
                }
                Value::Object(values) => {
                    for (key, child) in values {
                        if rows.len() >= MAX_JSON_ROWS || *visited >= 512 {
                            break;
                        }
                        visit(
                            child,
                            (
                                format!(
                                    "{path}[{}]",
                                    serde_json::to_string(key).unwrap_or_default()
                                ),
                                format!("{pointer}/{}", key.replace('~', "~0").replace('/', "~1")),
                            ),
                            depth + 1,
                            expanded,
                            needle,
                            rows,
                            visited,
                        );
                    }
                }
                _ => {}
            }
        }
    }
    let mut rows = Vec::new();
    visit(
        value,
        ("$".into(), String::new()),
        0,
        expanded,
        &needle.to_lowercase(),
        &mut rows,
        &mut 0,
    );
    rows
}

fn related<'a>(detail: &Value, snapshot: &'a Value) -> Vec<&'a Value> {
    let Some(at) = detail["at"].as_u64() else {
        return vec![];
    };
    let Some(path) = detail["path"].as_str() else {
        return vec![];
    };
    items(snapshot, "events")
        .iter()
        .filter(|event| {
            event["id"] != detail["id"]
                && event["id"].as_u64().is_some()
                && event["to"] == detail["to"]
                && event["method"] == detail["method"]
                && event["path"].as_str() == Some(path)
                && event["at"]
                    .as_u64()
                    .is_some_and(|time| time.abs_diff(at) <= 60_000)
        })
        .take(20)
        .collect()
}

fn body_view(s: &State, raw: &str, p: Palette) -> El {
    let mut view = col().key("body-view").gap(6.);
    let Some(parsed) = s.traffic.body_view.parsed.as_ref() else {
        return view.child(wrap(raw, p).key("body-raw"));
    };
    let state = &s.traffic.body_view;
    view = view.child(control_row().gap(5.).scroll_x().child(button(
        "body-mode",
        if state.raw {
            s.tr("JSON", "JSON", "JSON")
        } else {
            s.tr("Raw", "원문", "Raw")
        },
        p,
        |s| s.traffic.body_view.raw = !s.traffic.body_view.raw,
    )));
    if state.raw {
        return view.child(wrap(raw, p).key("body-raw"));
    }
    view = view.child(
        field(
            "body-search",
            &state.search,
            s.tr(
                "Search paths and values",
                "경로와 값 검색",
                "パスと値を検索",
            ),
            p,
            body_search,
        )
        .key("body-search-control"),
    );
    let rows = json_rows(parsed, &state.expanded, state.search.text.trim());
    for (i, item) in rows.into_iter().enumerate() {
        let path = item.path.clone();
        let copy_path = item.path.clone();
        let pointer = item.pointer.clone();
        let mut line = control_row().key(format!("body-row-{i}")).gap(4.);
        if item.container {
            line = line.child(button(
                format!("json-toggle-{i}"),
                if item.expanded { "−" } else { "+" },
                p,
                move |s| {
                    if !s.traffic.body_view.expanded.remove(&path) {
                        s.traffic.body_view.expanded.insert(path.clone());
                    }
                },
            ));
        }
        line = line
            .child(wrap(format!("{}: {}", item.path, item.value), p).grow(1.))
            .child(button(
                format!("json-path-{i}"),
                s.tr("Path", "경로", "パス"),
                p,
                move |s| s.copy(&copy_path),
            ));
        line = line.child(button(
            format!("json-value-{i}"),
            s.tr("Value", "값", "値"),
            p,
            move |s| {
                let value = s
                    .traffic
                    .body_view
                    .parsed
                    .as_ref()
                    .and_then(|root| root.pointer(&pointer))
                    .map(Value::to_string);
                if let Some(value) = value {
                    s.copy(&value);
                }
            },
        ));

        view = view.child(line);
    }
    view.child(
        label(
            s.tr(
                "Search covers up to 512 values; up to 200 rows and 32 levels are shown.",
                "최대 512개 값을 검색하며 200행과 32단계까지 표시합니다.",
                "最大512個の値を検索し、200行、32階層まで表示します。",
            ),
            11.,
            p.muted,
        )
        .wrap(),
    )
}

fn http_details(s: &State, d: &Value, p: Palette, body: Option<&str>, width: f32) -> El {
    let mut list = col().gap(8.);
    match s.traffic.tab {
        Tab::Overview => {
            let pending = s.tr("Pending", "진행 중", "処理中");
            let failure = super::failure_stage(s, d);
            if let Some(reason) = failure {
                list = list.child(
                    control_row()
                        .key("proxy-failure")
                        .gap(6.)
                        .child(icon("alert", 15., p.red))
                        .child(bold(reason, 13., p.red).wrap()),
                );
            }
            if let Some(url) =
                requested_url(d).or_else(|| route(&s.snapshot, d).map(|url| url.to_string()))
            {
                list = list.child(
                    col()
                        .gap(3.)
                        .child(bold("URL", 11.5, p.muted))
                        .child(wrap(url, p)),
                );
            } else {
                list = list.child(fact(s.tr("Path", "경로", "パス"), string(d, "path"), p));
            }
            list = list
                .child(fact(
                    s.tr("Method", "메서드", "メソッド"),
                    string(d, "method"),
                    p,
                ))
                .child(fact(
                    s.tr("Status", "상태", "状態"),
                    d["status"]
                        .as_u64()
                        .map(|v| v.to_string())
                        .unwrap_or_else(|| pending.into()),
                    p,
                ))
                .child(fact(
                    s.tr("Duration", "소요 시간", "所要時間"),
                    d["duration_ms"]
                        .as_u64()
                        .filter(|_| d["complete"] == true)
                        .map(|v| format!("{v} ms"))
                        .unwrap_or_else(|| pending.into()),
                    p,
                ))
                .child(fact(s.tr("Time", "시각", "時刻"), s.traffic.clock(d), p))
                .child(fact(
                    s.tr("Source", "출발지", "送信元"),
                    endpoint(d, true, &s.snapshot),
                    p,
                ))
                .child(fact(
                    s.tr("Destination", "대상", "宛先"),
                    endpoint(d, false, &s.snapshot),
                    p,
                ))
                .child(fact(
                    s.tr(
                        "Request / Response",
                        "요청 / 응답",
                        "リクエスト / レスポンス",
                    ),
                    format!(
                        "{}  →  {}",
                        byte_size(d["request_bytes"].as_u64().unwrap_or(0)),
                        byte_size(d["response_bytes"].as_u64().unwrap_or(0))
                    ),
                    p,
                ));
            if let Some(host) = d["request_host"].as_str().filter(|host| !host.is_empty()) {
                list = list.child(fact(s.tr("Host", "요청 도메인", "リクエスト先"), host, p));
            }
            if let Some(version) = d["http_version"].as_str() {
                list = list.child(fact(
                    s.tr("HTTP version", "HTTP 버전", "HTTP バージョン"),
                    version,
                    p,
                ));
            }
            if let Some(wait) = d["wait_ms"].as_u64() {
                list = list.child(fact(
                    s.tr("Until headers", "첫 응답까지", "応答ヘッダーまで"),
                    format!("{wait} ms"),
                    p,
                ));
                if let Some(duration) = d["duration_ms"].as_u64().filter(|_| d["complete"] == true)
                {
                    list = list.child(fact(
                        s.tr("Body transfer", "본문 받기", "本文の受信"),
                        format!("{} ms", duration.saturating_sub(wait)),
                        p,
                    ));
                }
            }
            if failure.is_none()
                && let Some(err) = d["error"].as_str()
            {
                list = list.child(wrap(err, p));
            }
            list = pairs(
                list,
                s.tr("Query parameters", "쿼리 매개변수", "クエリパラメーター"),
                items(d, "query"),
                |_| true,
                p,
            );
        }
        Tab::Compare => return super::comparison::view(s, d, p),
        Tab::Query => {
            list = pairs(
                list,
                s.tr("Query parameters", "쿼리 매개변수", "クエリパラメーター"),
                items(d, "query"),
                |_| true,
                p,
            );
        }
        Tab::Timing => {
            let pending = s.tr("Unavailable", "정보 없음", "情報なし");
            let wait = d["wait_ms"].as_u64();
            let duration = d["duration_ms"].as_u64().filter(|_| d["complete"] == true);
            list = list.child(fact(
                s.tr("Until headers", "응답 헤더까지", "応答ヘッダーまで"),
                wait.map(|v| format!("{v} ms"))
                    .unwrap_or_else(|| pending.into()),
                p,
            ));
            list = list.child(fact(
                s.tr("Body transfer", "본문 전송", "本文の転送"),
                duration
                    .zip(wait)
                    .map(|(total, wait)| format!("{} ms", total.saturating_sub(wait)))
                    .unwrap_or_else(|| pending.into()),
                p,
            ));
            list = list.child(super::waterfall::view(s, d, p, width));
        }
        Tab::Related => {
            list = list.child(
                label(
                    s.tr(
                        "Same path and nearby time; relationship is not verified.",
                        "같은 경로와 가까운 시각의 기록입니다. 요청 간 관계는 확인되지 않았습니다.",
                        "同じパスと近い時刻の記録です。関連性は確認されていません。",
                    ),
                    12.,
                    p.muted,
                )
                .wrap(),
            );
            for event in related(d, &s.snapshot) {
                let id = event["id"].as_u64().unwrap();
                list = list.child(button(
                    format!("related-{id}"),
                    format!("{} · {}", string(event, "method"), s.traffic.clock(event)),
                    p,
                    move |s| s.traffic.open(id),
                ));
            }
        }
        Tab::Headers | Tab::Cookies => {
            let cookies = s.traffic.tab == Tab::Cookies;
            let request = if cookies {
                s.tr("Request cookies", "요청 쿠키", "リクエスト Cookie")
            } else {
                s.tr("Request headers", "요청 헤더", "リクエストヘッダー")
            };
            let response = if cookies {
                s.tr("Response cookies", "응답 쿠키", "レスポンス Cookie")
            } else {
                s.tr("Response headers", "응답 헤더", "レスポンスヘッダー")
            };
            list = pairs(
                list,
                request,
                items(d, "request_headers"),
                |k| k.eq_ignore_ascii_case("cookie") == cookies,
                p,
            );
            list = pairs(
                list,
                response,
                items(d, "response_headers"),
                |k| k.eq_ignore_ascii_case("set-cookie") == cookies,
                p,
            );
        }
        Tab::Request | Tab::Response => {
            let request = s.traffic.tab == Tab::Request;
            let truncated = if request {
                "request_truncated"
            } else {
                "response_truncated"
            };
            let bytes = d[if request {
                "request_bytes"
            } else {
                "response_bytes"
            }]
            .as_u64()
            .unwrap_or(0);
            list = list.child(fact(
                s.tr("Transferred", "전송 크기", "転送サイズ"),
                byte_size(bytes),
                p,
            ));
            if let Some(body) = body {
                list = list.child(body_view(s, body, p));
            } else {
                let note = if d[truncated] == true {
                    s.tr(
                        "Body exceeded the 16 KiB limit or transfer was interrupted.",
                        "본문이 16 KiB 제한을 넘었거나 전송이 중단됐습니다.",
                        "本文が16 KiBの上限を超えたか、転送が中断されました。",
                    )
                } else if s.snapshot["capture"] != true {
                    s.tr(
                        "Body capture is currently off.",
                        "현재 본문 기록이 꺼져 있습니다.",
                        "現在、本文の記録はオフです。",
                    )
                } else if !request && d["complete"] != true {
                    s.tr(
                        "Waiting for response…",
                        "응답 대기 중…",
                        "レスポンスを待機中…",
                    )
                } else {
                    s.tr(
                        "No body was captured.",
                        "기록된 본문이 없습니다.",
                        "記録された本文はありません。",
                    )
                };
                list = list.child(
                    text(note)
                        .font(TextStyle::new(13., 400.))
                        .color(p.muted)
                        .wrap(),
                );
            }
        }
    }
    list
}

pub(super) fn view(s: &State, p: Palette, w: f32) -> El {
    let item = s.traffic.detail.as_ref();
    let direct = item.is_some_and(|d| tcp(d) || tls(d));
    let title = if direct {
        s.tr("Connection details", "연결 상세", "接続の詳細")
    } else {
        s.tr("Request details", "요청 상세", "リクエストの詳細")
    };
    let body = item.and_then(|d| formatted_body(s.traffic.tab, d));
    let mut header = control_row()
        .gap(5.)
        .child(bold(title, 15., p.ink).min_w(0.).grow(1.));
    if let Some(detail) = item.filter(|detail| can_pin(detail)) {
        let pinned = s
            .traffic
            .pinned
            .as_ref()
            .is_some_and(|value| value["id"] == detail["id"]);
        let hint = if pinned {
            s.tr("Unpin", "고정 해제", "固定解除")
        } else if s.traffic.pinned.is_some() {
            s.tr("Replace pinned request", "고정 요청 교체", "固定を入れ替え")
        } else {
            s.tr("Pin request", "요청 고정", "リクエストを固定")
        };
        header = header.child(
            tool(
                if pinned {
                    "unpin-request"
                } else {
                    "pin-request"
                },
                "pin",
                hint,
                if pinned {
                    Palette { ink: p.accent, ..p }
                } else {
                    p
                },
                move |s| {
                    if pinned {
                        s.traffic.unpin();
                    } else if let Some(detail) = s.traffic.detail.as_ref().filter(|d| can_pin(d)) {
                        s.traffic.pinned = Some(detail.clone());
                        if s.traffic.tab == Tab::Compare {
                            s.traffic
                                .comparison
                                .update(s.traffic.pinned.as_ref(), s.traffic.detail.as_ref());
                        }
                    }
                },
            )
            .checked(pinned)
            .fill(if pinned { p.soft } else { p.card }),
        );
    }
    if !direct && let Some(command) = item.and_then(|d| curl(&s.snapshot, d)) {
        header = header.child(button(
            "copy-curl",
            s.tr("Copy cURL", "cURL 복사", "cURL をコピー"),
            p,
            move |s| s.copy(&command),
        ));
    }
    if body.is_some() {
        header = header.child(tool(
            "copy-body",
            "copy",
            s.tr("Copy body", "본문 복사", "本文をコピー"),
            p,
            |s| {
                if let Some(raw) = s
                    .traffic
                    .detail
                    .as_ref()
                    .and_then(|d| formatted_body(s.traffic.tab, d))
                {
                    s.clipboard = Some(raw.to_owned());
                }
            },
        ));
    }
    header = header.child(tool(
        "close-inspector",
        "close",
        s.tr("Close", "닫기", "閉じる"),
        p,
        |s| s.traffic.close(),
    ));
    let mut panel = col()
        .w(w)
        .h_full()
        .padding(12.)
        .gap(7.)
        .fill(p.card)
        .child(header);
    if s.traffic.historical && item.is_some() {
        panel = panel.child(
            label(
                s.tr(
                    "No longer in history · Last available details",
                    "기록에서 밀려난 요청입니다. 마지막으로 수집한 내용을 표시합니다.",
                    "履歴から外れたため、最後に取得した内容を表示しています。",
                ),
                12.,
                p.muted,
            )
            .key("retained-detail")
            .wrap(),
        );
    }
    let Some(d) = item else {
        return panel.child(label(
            if s.traffic.historical {
                s.tr(
                    "Details unavailable",
                    "상세 정보를 사용할 수 없습니다",
                    "詳細を利用できません",
                )
            } else {
                s.tr("Loading…", "불러오는 중…", "読み込み中…")
            },
            13.,
            p.muted,
        ));
    };
    if !direct {
        let mut tabs = control_row()
            .key("inspector-tabs")
            .gap(1.)
            .h(31.)
            .scroll_x();
        for (i, (tab, title)) in [
            (Tab::Overview, s.tr("Overview", "개요", "概要")),
            (Tab::Headers, s.tr("Headers", "헤더", "ヘッダー")),
            (Tab::Cookies, s.tr("Cookies", "쿠키", "Cookie")),
            (Tab::Request, s.tr("Request", "요청", "リクエスト")),
            (Tab::Response, s.tr("Response", "응답", "レスポンス")),
            (Tab::Query, s.tr("Query", "쿼리", "クエリ")),
            (Tab::Timing, s.tr("Timing", "시간", "時間")),
            (Tab::Related, s.tr("Related", "참고 기록", "参考記録")),
            (Tab::Compare, s.tr("Compare", "비교", "比較")),
        ]
        .into_iter()
        .enumerate()
        {
            let selected = tab == s.traffic.tab;
            tabs = tabs.child(
                control_row()
                    .key(format!("inspector-tab-{i}"))
                    .role("button")
                    .label(title)
                    .focusable(true)
                    .checked(selected)
                    .h(26.)
                    .px(6.)
                    .radius(6.)
                    .center()
                    .fill(if selected { p.soft } else { p.card })
                    .hover(p.hover)
                    .on_press(move |s: &mut State, tx: &mut rune::Tx| {
                        tx.instant();
                        if s.traffic.tab != tab {
                            if tab == Tab::Compare {
                                s.traffic
                                    .comparison
                                    .update(s.traffic.pinned.as_ref(), s.traffic.detail.as_ref());
                            } else {
                                s.traffic.comparison = Default::default();
                            }
                            if let Some(detail) = &s.traffic.detail {
                                s.traffic.body_view.update(detail, tab);
                            }
                        }
                        s.traffic.tab = tab
                    })
                    .child(bold(title, 11.5, if selected { p.accent } else { p.muted })),
            );
        }
        panel = panel.child(tabs);
    }
    let content = if tls(d) {
        col()
            .gap(10.)
            .child(bold(super::failure_stage(s, d).unwrap_or("TLS"), 14., p.red).key("proxy-failure"))
            .child(fact(s.tr("Domain", "요청 도메인", "リクエスト先"), string(d, "request_host"), p))
            .child(fact(s.tr("Time", "시각", "時刻"), s.traffic.clock(d), p))
            .child(label(s.tr(
                "The TLS connection ended before the proxy received an HTTP request. Check the site address and certificate trust.",
                "HTTP 요청을 받기 전에 TLS 연결이 끊겼습니다. 사이트 주소와 인증서 신뢰 설정을 확인하세요.",
                "HTTP リクエストの前に TLS 接続が終了しました。サイトのアドレスと証明書の信頼設定を確認してください。",
            ), 12., p.muted).wrap())
    } else if direct {
        tcp_details(s, d, p)
    } else {
        http_details(s, d, p, body, w)
    };
    panel.child(
        content
            .key(format!("inspect-{}-{:?}", d["id"], s.traffic.tab))
            .scroll(ScrollSpec::default())
            .grow(1.)
            .min_h(0.),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn curl_omits_sensitive_fields_and_stays_on_the_local_project() {
        let snapshot = json!({"projects":[{"id":"api","url":"https://studio.localhost:47832"}]});
        let mut data =
            json!({"to":"api","method":"POST","path":"/orders?q=omit","request_body":"omit"});
        assert_eq!(
            curl(&snapshot, &data).unwrap(),
            "curl -X 'POST' 'https://studio.localhost:47832/orders'"
        );
        let clean = json!({"projects":[{"id":"api","url":"https://studio.localhost"}]});
        assert_eq!(
            curl(&clean, &data).unwrap(),
            "curl -X 'POST' 'https://studio.localhost/orders'"
        );
        for path in ["//outside.example/", "/\\outside.example", "outside"] {
            data["path"] = json!(path);
            assert!(curl(&snapshot, &data).is_none());
        }
    }
    #[test]
    fn changed_site_origin_does_not_redirect_curl_to_another_environment() {
        let snapshot = json!({"projects":[{"id":"api","url":"https://current.localhost"}]});
        let d = json!({"to":"api","method":"GET","path":"/orders","request_host":"prior.localhost","request_scheme":"https"});
        assert_eq!(
            requested_url(&d).as_deref(),
            Some("https://prior.localhost/orders")
        );
        assert!(curl(&snapshot, &d).is_none());
        assert!(!can_pin(&json!({"id":9,"kind":"tls","complete":true})));
    }

    #[test]
    fn original_host_survives_project_changes_without_enabling_replay() {
        let event = json!({"to":"unrouted:missing.localhost", "request_host":"missing.localhost:47832", "request_scheme":"https", "path":"/orders?secret=omit", "method":"GET"});
        assert_eq!(
            requested_url(&event).as_deref(),
            Some("https://missing.localhost:47832/orders")
        );
        assert!(curl(&json!({"projects":[]}), &event).is_none());
        let mut invalid = event.clone();
        invalid["request_host"] = json!("user@evil.example");
        assert!(requested_url(&invalid).is_none());
    }
    #[test]
    fn json_tree_expands_searches_and_limits_rows() {
        let value = json!({"items": [1, 2], "secret": "[redacted]"});
        let mut expanded = BTreeSet::new();
        assert_eq!(json_rows(&value, &expanded, "").len(), 1);
        expanded.insert("$".into());
        let rows = json_rows(&value, &expanded, "");
        assert!(
            rows.iter()
                .any(|row| row.path == "$[\"items\"]" && row.container)
        );
        let found = json_rows(&value, &BTreeSet::new(), "redacted");
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].value, "\"[redacted]\"");
        let many = Value::Array((0..1000).map(|v| json!(v)).collect());
        assert_eq!(json_rows(&many, &expanded, "").len(), MAX_JSON_ROWS);
        assert!(json_rows(&many, &expanded, "not found").is_empty());
        let nested = format!(
            "{}\"{}\"{}",
            "[".repeat(100),
            "x".repeat(16_000),
            "]".repeat(100)
        );
        let deep: Value = serde_json::from_str(&nested).unwrap();
        assert!(json_rows(&deep, &BTreeSet::new(), "x").is_empty());
        let special = json!({"a/b~c": 7});
        let row = json_rows(&special, &expanded, "7").pop().unwrap();
        assert_eq!(special.pointer(&row.pointer), Some(&json!(7)));
    }

    #[test]
    fn related_events_require_path_and_nearby_time() {
        let detail = json!({"id":1,"path":"/orders","at":100_000});
        let snapshot = json!({"events":[
            {"id":1,"path":"/orders","at":100_000},
            {"id":2,"path":"/orders","at":160_000},
            {"id":3,"path":"/orders","at":160_001},
            {"id":4,"path":"/other","at":100_000},
            {"id":5,"path":"/orders"}
        ]});
        let matches = related(&detail, &snapshot);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0]["id"], 2);
    }

    #[test]
    fn a_late_span_preserves_response_search_and_expansion() {
        let mut traffic = super::super::Traffic::default();
        traffic.open(1);
        traffic.tab = Tab::Response;
        let mut detail = json!({"id":1,"complete":true,"response_body":"{\"result\":true}"});
        assert!(traffic.receive(1, detail.clone()));
        traffic.body_view.search = TextEdit::new("result");
        traffic.body_view.expanded.clear();
        detail["spans"] = json!([{"kind":"db"}]);
        assert!(traffic.receive(1, detail));
        assert_eq!(traffic.body_view.search.text, "result");
        assert!(traffic.body_view.expanded.is_empty());
    }

    #[test]
    fn body_tabs_preserve_raw_captured_content() {
        let detail = json!({"request_body":"{\"a\":1}","response_body":"[1]"});
        assert_eq!(formatted_body(Tab::Request, &detail), Some("{\"a\":1}"));
        assert_eq!(formatted_body(Tab::Response, &detail), Some("[1]"));
        assert_eq!(formatted_body(Tab::Headers, &detail), None);
    }
    #[test]
    fn body_state_opens_first_level_and_resets_between_tabs() {
        let mut state = BodyView::default();
        let detail = json!({"request_body":"{\"items\":[\"demo-product\",\"widgets\"]}","response_body":"{\"result\":true}"});
        state.update(&detail, Tab::Overview);
        state.update(&detail, Tab::Request);
        let rows = json_rows(state.parsed.as_ref().unwrap(), &state.expanded, "");
        assert!(rows.iter().any(|row| row.value.contains("demo-product")));
        assert!(rows.iter().any(|row| row.value.contains("widgets")));
        state.search = TextEdit::new("demo");
        state.raw = true;
        state.update(&detail, Tab::Response);
        assert!(state.search.text.is_empty());
        assert!(!state.raw);
        assert!(state.expanded.contains("$"));
        assert!(!state.expanded.contains("$[\"items\"]"));
    }
    #[test]
    fn only_completed_identified_http_requests_can_be_pinned() {
        assert!(can_pin(&json!({"id":1,"complete":true})));
        assert!(!can_pin(&json!({"id":1,"complete":false})));
        assert!(!can_pin(&json!({"id":1,"complete":true,"kind":"tcp"})));
        assert!(!can_pin(&json!({"complete":true})));
    }
}
