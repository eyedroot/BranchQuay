use crate::{State, design::*};
use rune::{El, col, el};
use serde_json::Value;

const LIMIT: usize = 64;

struct Span<'a> {
    value: &'a Value,
    start: u64,
    end: u64,
}

fn spans(detail: &Value) -> Vec<Span<'_>> {
    let mut spans: Vec<_> = detail["spans"]
        .as_array()
        .into_iter()
        .flatten()
        .take(LIMIT)
        .filter_map(|value| {
            let start = value["start_ns"].as_u64()?;
            let end = value["end_ns"].as_u64()?;
            (end >= start).then_some(Span { value, start, end })
        })
        .collect();
    spans.sort_by_key(|span| span.start);
    spans
}

fn trace_id(detail: &Value) -> Option<&str> {
    detail["trace_context"].as_str().filter(|id| {
        id.len() == 32 && id.bytes().all(|c| c.is_ascii_hexdigit()) && id.bytes().any(|c| c != b'0')
    })
}

fn display_label(value: &Value) -> Option<&str> {
    value
        .as_str()
        .filter(|text| !text.is_empty() && text.len() <= 256 && !text.chars().any(char::is_control))
}

fn geometry(start: u64, end: u64, first: u64, last: u64, width: f32) -> (f32, f32) {
    let total = last.saturating_sub(first).max(1) as f64;
    let left = (start.saturating_sub(first) as f64 / total * width as f64) as f32;
    let duration = (end.saturating_sub(start) as f64 / total * width as f64) as f32;
    (
        left.clamp(0., width),
        duration.clamp(0., (width - left).max(0.)),
    )
}

pub(super) fn view(s: &State, detail: &Value, p: Palette, width: f32) -> El {
    let mut content = col().key("trace-waterfall").gap(7.).child(bold(
        s.tr("Trace spans", "요청 처리 구간", "トレース span"),
        14.,
        p.ink,
    ));
    if s.snapshot["otlp"] != true {
        return content.child(
            label(
                s.tr(
                    "Enable OTLP JSON in Settings > Flow to receive spans.",
                    "처리 구간을 보려면 설정 > 흐름과 요청에서 OTLP JSON을 켜세요.",
                    "span を受信するには設定 > Flow で OTLP JSON を有効にしてください。",
                ),
                12.,
                p.muted,
            )
            .wrap(),
        );
    }
    let Some(id) = trace_id(detail) else {
        return content.child(
            label(
                s.tr(
                    "No traceparent was recorded for this request.",
                    "이 요청에 기록된 traceparent가 없습니다.",
                    "このリクエストに traceparent は記録されていません。",
                ),
                12.,
                p.muted,
            )
            .wrap(),
        );
    };
    content = content.child(label(format!("Trace ID  {id}"), 11., p.muted).selectable(true));
    let spans = spans(detail);
    if spans.is_empty() {
        return content.child(
            label(
                s.tr(
                    "Waiting for spans, or no valid spans received.",
                    "추적 ID가 일치하는 구간을 기다리고 있습니다.",
                    "span の受信待ち、または有効な span がありません。",
                ),
                12.,
                p.muted,
            )
            .wrap(),
        );
    }
    let first = spans[0].start;
    let last = spans.iter().map(|span| span.end).max().unwrap_or(first);
    let bar_width = (width - 34.).max(40.);
    for span in &spans {
        let fallback = s.tr("Hidden", "숨김", "非表示");
        let name = display_label(&span.value["name"]).unwrap_or(fallback);
        let service = display_label(&span.value["service"]).unwrap_or(fallback);
        let db = display_label(&span.value["db"]);
        let error = span.value["error"] == true;
        let (left, length) = geometry(span.start, span.end, first, last, bar_width);
        let millis = (span.end - span.start) as f64 / 1_000_000.;
        let description = format!(
            "{service}{}{}  ·  {millis:.2} ms",
            db.map(|db| format!("  ·  {db}")).unwrap_or_default(),
            if error {
                format!("  ·  {}", s.tr("Error", "오류", "エラー"))
            } else {
                String::new()
            }
        );
        content = content.child(
            col()
                .gap(3.)
                .py(4.)
                .child(control_row().child(bold(name, 12., p.ink).min_w(0.).grow(1.)))
                .child(label(description, 11., if error { p.red } else { p.muted }))
                .child(
                    el().w(bar_width).h(8.).radius(4.).fill(p.soft).child(
                        el().absolute(left, 1.)
                            .w(length.max(2.).min((bar_width - left).max(0.)))
                            .h(6.)
                            .radius(3.)
                            .fill(if error { p.red } else { p.accent }),
                    ),
                ),
        );
    }
    if detail["spans"]
        .as_array()
        .is_some_and(|items| items.len() > LIMIT)
    {
        content = content.child(label(
            s.tr(
                "Showing up to 64 spans.",
                "최대 64개 구간을 표시합니다.",
                "最大64件の span を表示しています。",
            ),
            11.,
            p.muted,
        ));
    }
    content
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn sorts_and_rejects_invalid_times_without_following_parents() {
        let detail = json!({"spans":[{"id":"a","parent":"b","start_ns":20,"end_ns":30},{"id":"b","parent":"a","start_ns":10,"end_ns":10},{"start_ns":3,"end_ns":2},{"start_ns":-1,"end_ns":5}]});
        let found = spans(&detail);
        assert_eq!(
            found.iter().map(|s| s.start).collect::<Vec<_>>(),
            vec![10, 20]
        );
    }
    #[test]
    fn geometry_shares_a_common_origin_and_handles_zero_duration() {
        assert_eq!(geometry(20, 30, 10, 30, 100.), (50., 50.));
        assert_eq!(geometry(10, 10, 10, 10, 100.), (0., 0.));
        assert_eq!(geometry(u64::MAX, u64::MAX, 0, u64::MAX, 100.), (100., 0.));
    }
    #[test]
    fn validates_trace_and_display_labels() {
        assert!(trace_id(&json!({"trace_context":"0123456789abcdef0123456789abcdef"})).is_some());
        assert!(trace_id(&json!({"trace_context":"00000000000000000000000000000000"})).is_none());
        assert_eq!(display_label(&json!("db-primary")), Some("db-primary"));
        assert_eq!(display_label(&json!("HTTP GET")), Some("HTTP GET"));
        assert_eq!(display_label(&json!("bad\nvalue")), None);
    }
    #[test]
    fn caps_input_before_sorting() {
        let rows: Vec<_> = (0..70).map(|i| json!({"start_ns":i,"end_ns":i})).collect();
        assert_eq!(spans(&json!({"spans":rows})).len(), 64);
    }
}
