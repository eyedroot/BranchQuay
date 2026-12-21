use super::{items, tcp};
use crate::{State, design::*};
use rune::{El, col, text};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

const MAX_CHANGES: usize = 100;
const MAX_VISITED: usize = 512;
const MAX_DEPTH: usize = 32;

#[derive(Debug, PartialEq, Eq)]
struct Change {
    path: String,
    before: Option<String>,
    after: Option<String>,
}

fn display(value: &Value) -> String {
    let value = value.to_string();
    if value.chars().count() > 256 {
        format!("{}…", value.chars().take(256).collect::<String>())
    } else {
        value
    }
}

fn json_changes(before: &Value, after: &Value) -> (Vec<Change>, bool) {
    fn visit(
        before: Option<&Value>,
        after: Option<&Value>,
        path: String,
        depth: usize,
        visited: &mut usize,
        changes: &mut Vec<Change>,
        limited: &mut bool,
    ) {
        if before == after {
            return;
        }
        if *visited >= MAX_VISITED
            || changes.len() >= MAX_CHANGES
            || depth >= MAX_DEPTH
            || path.len() > 512
        {
            *limited = true;
            return;
        }
        *visited += 1;
        match (before, after) {
            (Some(Value::Object(left)), Some(Value::Object(right))) => {
                let keys: BTreeSet<_> = left.keys().chain(right.keys()).collect();
                for key in keys {
                    if *limited {
                        break;
                    }
                    visit(
                        left.get(key),
                        right.get(key),
                        format!("{path}[{}]", serde_json::to_string(key).unwrap_or_default()),
                        depth + 1,
                        visited,
                        changes,
                        limited,
                    );
                }
            }
            (Some(Value::Array(left)), Some(Value::Array(right))) => {
                for index in 0..left.len().max(right.len()) {
                    if *limited {
                        break;
                    }
                    visit(
                        left.get(index),
                        right.get(index),
                        format!("{path}[{index}]"),
                        depth + 1,
                        visited,
                        changes,
                        limited,
                    );
                }
            }
            _ => changes.push(Change {
                path,
                before: before.map(display),
                after: after.map(display),
            }),
        }
    }
    let mut changes = Vec::new();
    let mut limited = false;
    visit(
        Some(before),
        Some(after),
        "$".into(),
        0,
        &mut 0,
        &mut changes,
        &mut limited,
    );
    (changes, limited)
}

fn header_changes(before: &Value, after: &Value, key: &str) -> Vec<Change> {
    fn headers(value: &Value, key: &str) -> BTreeMap<String, Vec<String>> {
        let mut result = BTreeMap::<String, Vec<String>>::new();
        for pair in items(value, key) {
            if let (Some(name), Some(value)) = (pair[0].as_str(), pair[1].as_str()) {
                result
                    .entry(name.to_ascii_lowercase())
                    .or_default()
                    .push(value.to_owned());
            }
        }
        result
    }
    let left = headers(before, key);
    let right = headers(after, key);
    let keys: BTreeSet<_> = left.keys().chain(right.keys()).collect();
    keys.into_iter()
        .filter_map(|name| {
            let before = left.get(name);
            let after = right.get(name);
            (before != after).then(|| Change {
                path: name.clone(),
                before: before.map(|v| v.join(", ")),
                after: after.map(|v| v.join(", ")),
            })
        })
        .take(MAX_CHANGES)
        .collect()
}

#[derive(Default)]
pub(super) struct Comparison {
    request: Option<(Vec<Change>, bool)>,
    response: Option<(Vec<Change>, bool)>,
}

impl Comparison {
    pub(super) fn update(&mut self, pinned: Option<&Value>, current: Option<&Value>) {
        fn compare(pinned: &Value, current: &Value, key: &str) -> Option<(Vec<Change>, bool)> {
            let parse = |value: &Value| {
                value[key]
                    .as_str()
                    .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
            };
            Some(json_changes(&parse(pinned)?, &parse(current)?))
        }
        *self = match pinned.zip(current) {
            Some((pinned, current)) if !tcp(current) && current["complete"] == true => Self {
                request: compare(pinned, current, "request_body"),
                response: compare(pinned, current, "response_body"),
            },
            _ => Self::default(),
        };
    }
}

fn line(value: impl Into<String>, p: Palette) -> El {
    text(value.into())
        .font(code_style(12.).lh(18.))
        .color(p.ink)
        .wrap()
        .wrap_anywhere()
        .selectable(true)
        .min_w(0.)
}

fn changes_view(s: &State, mut content: El, changes: &[Change], p: Palette) -> El {
    if changes.is_empty() {
        return content.child(label(
            s.tr("No differences", "차이 없음", "差分なし"),
            12.,
            p.muted,
        ));
    }
    for change in changes {
        if !change.path.is_empty() {
            content = content.child(bold(&change.path, 12., p.ink).wrap_anywhere());
        }
        content = content
            .child(line(
                format!(
                    "{}: {}",
                    s.tr("Pinned", "고정", "固定"),
                    change.before.as_deref().unwrap_or("—")
                ),
                p,
            ))
            .child(line(
                format!(
                    "{}: {}",
                    s.tr("Current", "현재", "現在"),
                    change.after.as_deref().unwrap_or("—")
                ),
                p,
            ));
    }
    content
}

pub(super) fn view(s: &State, current: &Value, p: Palette) -> El {
    let mut content = col().gap(8.);
    let Some(pinned) = s.traffic.pinned.as_ref() else {
        return content.child(
            label(
                s.tr(
                    "Pin a completed request to compare.",
                    "완료된 요청을 고정하면 비교할 수 있습니다.",
                    "完了したリクエストを固定すると比較できます。",
                ),
                13.,
                p.muted,
            )
            .wrap(),
        );
    };
    content = content.child(
        label(
            format!(
                "{} #{}",
                s.tr("Pinned request", "고정 요청", "固定リクエスト"),
                pinned["id"].as_u64().unwrap_or(0)
            ),
            12.,
            p.muted,
        )
        .wrap(),
    );
    if tcp(current) || current["complete"] != true {
        return content.child(
            label(
                s.tr(
                    "Select a completed HTTP request to compare.",
                    "완료된 HTTP 요청을 선택해 비교하세요.",
                    "完了したHTTPリクエストを選択してください。",
                ),
                13.,
                p.muted,
            )
            .wrap(),
        );
    }
    for (key, title) in [
        ("method", s.tr("Method", "메서드", "メソッド")),
        ("path", s.tr("Path", "경로", "パス")),
        ("status", s.tr("Status", "상태", "状態")),
        (
            "wait_ms",
            s.tr(
                "Until headers (ms)",
                "응답 헤더까지 (ms)",
                "応答ヘッダーまで (ms)",
            ),
        ),
        (
            "duration_ms",
            s.tr("Duration (ms)", "소요 시간 (ms)", "所要時間 (ms)"),
        ),
    ] {
        let before = pinned.get(key).filter(|v| !v.is_null()).map(display);
        let after = current.get(key).filter(|v| !v.is_null()).map(display);
        content = content.child(bold(title, 13., p.ink));
        content = changes_view(
            s,
            content,
            &[Change {
                path: String::new(),
                before,
                after,
            }],
            p,
        );
    }
    let transfer = |value: &Value| {
        value["duration_ms"]
            .as_u64()
            .zip(value["wait_ms"].as_u64())
            .map(|(duration, wait)| duration.saturating_sub(wait).to_string())
    };
    content = content.child(bold(
        s.tr("Body transfer (ms)", "본문 전송 (ms)", "本文の転送 (ms)"),
        13.,
        p.ink,
    ));
    content = changes_view(
        s,
        content,
        &[Change {
            path: String::new(),
            before: transfer(pinned),
            after: transfer(current),
        }],
        p,
    );
    for (key, title) in [
        (
            "request_headers",
            s.tr("Request headers", "요청 헤더", "リクエストヘッダー"),
        ),
        (
            "response_headers",
            s.tr("Response headers", "응답 헤더", "レスポンスヘッダー"),
        ),
    ] {
        content = content.child(bold(title, 13., p.ink));
        content = changes_view(s, content, &header_changes(pinned, current, key), p);
    }
    for (comparison, title) in [
        (
            &s.traffic.comparison.request,
            s.tr("Request JSON", "요청 JSON", "リクエスト JSON"),
        ),
        (
            &s.traffic.comparison.response,
            s.tr("Response JSON", "응답 JSON", "レスポンス JSON"),
        ),
    ] {
        content = content.child(bold(title, 13., p.ink));
        match comparison {
            Some((changes, limited)) => {
                content = changes_view(s, content, changes, p);
                if *limited {
                    content = content.child(
                        label(
                            s.tr(
                                "Comparison limit reached.",
                                "비교 표시 제한에 도달했습니다.",
                                "比較の表示上限に達しました。",
                            ),
                            12.,
                            p.muted,
                        )
                        .wrap(),
                    );
                }
            }
            None => {
                content = content.child(
                    label(
                        s.tr(
                            "JSON unavailable for one or both requests.",
                            "한쪽 또는 양쪽 요청에 JSON이 없습니다.",
                            "一方または両方のJSONを利用できません。",
                        ),
                        12.,
                        p.muted,
                    )
                    .wrap(),
                )
            }
        }
    }

    content
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn compares_masked_json_fields_and_distinguishes_missing_from_null() {
        let before = json!({"user":{"token":"[redacted]","name":"old"},"items":[1,null]});
        let after = json!({"user":{"token":"[redacted]","name":"new"},"items":[1],"added":null});
        let (changes, limited) = json_changes(&before, &after);
        assert!(!limited);
        assert_eq!(changes.len(), 3);
        assert!(changes.iter().any(|c| c.path == "$[\"user\"][\"name\"]"
            && c.before.as_deref() == Some("\"old\"")
            && c.after.as_deref() == Some("\"new\"")));
        assert!(changes.iter().any(|c| c.path == "$[\"items\"][1]"
            && c.before.as_deref() == Some("null")
            && c.after.is_none()));
        assert!(!changes.iter().any(|c| c.path.contains("token")));
    }

    #[test]
    fn header_comparison_preserves_duplicates_and_ignores_name_case() {
        let before =
            json!({"request_headers":[["X-Test","one"],["x-test","two"],["cookie","[redacted]"]]});
        let after = json!({"request_headers":[["x-test","one"],["X-Test","three"],["Cookie","[redacted]"]]});
        let changes = header_changes(&before, &after, "request_headers");
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].path, "x-test");
        assert_eq!(changes[0].before.as_deref(), Some("one, two"));
        assert_eq!(changes[0].after.as_deref(), Some("one, three"));
    }

    #[test]
    fn limits_large_comparisons_and_marks_missing_bodies() {
        let before = json!(vec![0; 1000]);
        let after = json!(vec![1; 1000]);
        let (changes, limited) = json_changes(&before, &after);
        assert_eq!(changes.len(), MAX_CHANGES);
        assert!(limited);
        let mut cache = Comparison::default();
        cache.update(
            Some(&json!({"request_body":"{\"x\":1}","complete":true})),
            Some(&json!({"request_body":"{\"x\":2}","complete":true})),
        );
        assert_eq!(cache.request.as_ref().unwrap().0.len(), 1);
        assert!(cache.response.is_none());
        cache.update(None, None);
        assert!(cache.request.is_none());
    }
}
