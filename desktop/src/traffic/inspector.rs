use super::{byte_size, endpoint, items, name, string, tcp};
use crate::{State, design::*};
use rune::{El, ScrollSpec, TextStyle, col, row, text};
use serde_json::Value;
use url::Url;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Tab {
    #[default]
    Overview,
    Headers,
    Cookies,
    Request,
    Response,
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

fn curl(snapshot: &Value, event: &Value) -> Option<String> {
    let url = route(snapshot, event)?;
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
    row()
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

fn formatted_body(tab: Tab, detail: &Value) -> Option<String> {
    let key = match tab {
        Tab::Request => "request_body",
        Tab::Response => "response_body",
        _ => return None,
    };
    let raw = detail[key].as_str()?;
    Some(
        serde_json::from_str::<Value>(raw)
            .ok()
            .and_then(|v| serde_json::to_string_pretty(&v).ok())
            .unwrap_or_else(|| raw.into()),
    )
}

fn http_details(s: &State, d: &Value, p: Palette, body: Option<&str>) -> El {
    let mut list = col().gap(8.);
    match s.traffic.tab {
        Tab::Overview => {
            let pending = s.tr("Pending", "진행 중", "処理中");
            if let Some(url) = route(&s.snapshot, d) {
                list = list.child(fact("URL", url.as_str(), p));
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
            if let Some(err) = d["error"].as_str() {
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
            if let Some(body) = body {
                list = list.child(wrap(body, p));
            } else {
                let note = if d[truncated] == true {
                    s.tr(
                        "Body exceeded the limit or transfer was interrupted.",
                        "본문이 제한을 넘었거나 전송이 중단됐습니다.",
                        "本文が上限を超えたか、転送が中断されました。",
                    )
                } else if s.snapshot["capture"] != true {
                    s.tr(
                        "Body capture is off.",
                        "본문 기록이 꺼져 있습니다.",
                        "本文の記録はオフです。",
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
    let direct = item.is_some_and(tcp);
    let title = if direct {
        s.tr("Connection details", "연결 상세", "接続の詳細")
    } else {
        s.tr("Request details", "요청 상세", "リクエストの詳細")
    };
    let body = item.and_then(|d| formatted_body(s.traffic.tab, d));
    let mut header = row()
        .center_y()
        .gap(5.)
        .child(bold(title, 15., p.ink).min_w(0.).grow(1.));
    if !direct && let Some(command) = item.and_then(|d| curl(&s.snapshot, d)) {
        header = header.child(button(
            "copy-curl",
            s.tr("Copy cURL", "cURL 복사", "cURL をコピー"),
            p,
            move |s| s.copy(&command),
        ));
    }
    if let Some(value) = body.clone() {
        header = header.child(tool(
            "copy-body",
            "copy",
            s.tr("Copy body", "본문 복사", "本文をコピー"),
            p,
            move |s| s.copy(&value),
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
    let Some(d) = item else {
        return panel.child(label(
            s.tr("Loading…", "불러오는 중…", "読み込み中…"),
            13.,
            p.muted,
        ));
    };
    if !direct {
        let mut tabs = row().gap(1.).h(31.).center_y().scroll_x();
        for (i, (tab, title)) in [
            (Tab::Overview, s.tr("Overview", "개요", "概要")),
            (Tab::Headers, s.tr("Headers", "헤더", "ヘッダー")),
            (Tab::Cookies, s.tr("Cookies", "쿠키", "Cookie")),
            (Tab::Request, s.tr("Request", "요청", "リクエスト")),
            (Tab::Response, s.tr("Response", "응답", "レスポンス")),
        ]
        .into_iter()
        .enumerate()
        {
            let selected = tab == s.traffic.tab;
            tabs = tabs.child(
                row()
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
                        s.traffic.tab = tab
                    })
                    .child(bold(title, 11.5, if selected { p.accent } else { p.muted })),
            );
        }
        panel = panel.child(tabs);
    }
    let content = if direct {
        tcp_details(s, d, p)
    } else {
        http_details(s, d, p, body.as_deref())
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
        for path in ["//outside.example/", "/\\outside.example", "outside"] {
            data["path"] = json!(path);
            assert!(curl(&snapshot, &data).is_none());
        }
    }
}
