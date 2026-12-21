use anyhow::{Context, Result};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::VecDeque;

const TRACE_LIMIT: usize = 64;
const SPAN_LIMIT: usize = 64;

#[derive(Default)]
pub(crate) struct Traces {
    traces: VecDeque<(String, Vec<Span>)>,
}

#[derive(Serialize)]
struct Span {
    id: String,
    parent: Option<String>,
    service: String,
    name: &'static str,
    start_ns: u64,
    end_ns: u64,
    db: Option<String>,
    error: bool,
}

fn hex_id(value: &str, digits: usize) -> bool {
    value.len() == digits
        && value.bytes().all(|c| c.is_ascii_hexdigit())
        && value.bytes().any(|c| c != b'0')
}

fn trace_id(header: &str) -> Option<&str> {
    let mut parts = header.split('-');
    let (version, trace, parent, flags) =
        (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (version == "00"
        && hex_id(trace, 32)
        && hex_id(parent, 16)
        && flags.len() == 2
        && flags.bytes().all(|c| c.is_ascii_hexdigit())
        && !header.bytes().any(|c| c.is_ascii_uppercase())
        && parts.next().is_none())
    .then_some(trace)
}

fn attr<'a>(object: &'a Value, name: &str) -> Option<&'a str> {
    object["attributes"]
        .as_array()?
        .iter()
        .find(|v| v["key"] == name)?["value"]["stringValue"]
        .as_str()
}

fn identifier(name: &str) -> Option<&str> {
    (!name.is_empty()
        && name.len() <= 64
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)))
    .then_some(name)
}

fn timestamp(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

impl Span {
    fn read(raw: &Value, service: &str) -> Option<Self> {
        let id = raw["spanId"].as_str().filter(|id| hex_id(id, 16))?;
        let parent = raw["parentSpanId"].as_str().filter(|v| !v.is_empty());
        if parent.is_some_and(|v| !hex_id(v, 16)) {
            return None;
        }
        let start_ns = timestamp(&raw["startTimeUnixNano"])?;
        let end_ns = timestamp(&raw["endTimeUnixNano"])?;
        if end_ns < start_ns {
            return None;
        }
        let db = attr(raw, "db.system.name")
            .or_else(|| attr(raw, "db.system"))
            .and_then(identifier);
        // Span names and statements can contain raw SQL, URLs and user input. Keep only known operation labels.
        let name = if db.is_some() {
            let op = attr(raw, "db.operation.name")
                .or_else(|| attr(raw, "db.operation"))
                .unwrap_or("");
            [
                "SELECT", "INSERT", "UPDATE", "DELETE", "COMMIT", "ROLLBACK", "GET", "SET", "FIND",
                "COUNT",
            ]
            .into_iter()
            .find(|v| v.eq_ignore_ascii_case(op))
            .unwrap_or("DB")
        } else if let Some(method) =
            attr(raw, "http.request.method").or_else(|| attr(raw, "http.method"))
        {
            ["GET", "POST", "PUT", "DELETE", "PATCH", "HEAD", "OPTIONS"]
                .into_iter()
                .find(|v| v.eq_ignore_ascii_case(method))
                .unwrap_or("HTTP")
        } else {
            match raw["kind"].as_u64() {
                Some(2) => "Server",
                Some(3) => "Client",
                Some(4) => "Producer",
                Some(5) => "Consumer",
                _ => "Internal",
            }
        };
        Some(Self {
            id: id.to_ascii_lowercase(),
            parent: parent.map(str::to_ascii_lowercase),
            service: service.to_owned(),
            name,
            start_ns,
            end_ns,
            db: db.map(str::to_owned),
            error: raw["status"]["code"] == 2,
        })
    }
}

impl Traces {
    pub fn accept(&mut self, input: &Value) -> Result<Value> {
        let resources = input["resourceSpans"]
            .as_array()
            .context("Missing resourceSpans")?;
        let mut rejected = 0u64;
        for resource in resources {
            let service = attr(&resource["resource"], "service.name")
                .and_then(identifier)
                .unwrap_or("service");
            for scope in resource["scopeSpans"].as_array().into_iter().flatten() {
                for raw in scope["spans"].as_array().into_iter().flatten() {
                    let Some(trace) = raw["traceId"].as_str().filter(|v| hex_id(v, 32)) else {
                        rejected += 1;
                        continue;
                    };
                    let Some(span) = Span::read(raw, service) else {
                        rejected += 1;
                        continue;
                    };
                    let key = trace.to_ascii_lowercase();
                    let i = self.traces.iter().position(|(id, _)| id == &key);
                    let mut entry = i
                        .and_then(|i| self.traces.remove(i))
                        .unwrap_or_else(|| (key, Vec::new()));
                    if let Some(existing) = entry.1.iter_mut().find(|v| v.id == span.id) {
                        *existing = span;
                    } else if entry.1.len() < SPAN_LIMIT {
                        entry.1.push(span);
                    } else {
                        rejected += 1;
                    }
                    self.traces.push_front(entry);
                    self.traces.truncate(TRACE_LIMIT);
                }
            }
        }
        if rejected > 0 {
            Ok(
                json!({"partialSuccess":{"rejectedSpans":rejected.to_string(),"errorMessage":"Invalid span or per-trace limit reached"}}),
            )
        } else {
            Ok(json!({}))
        }
    }

    pub fn attach(&self, detail: &mut Value) {
        let Some(headers) = detail["request_headers"].as_array() else {
            return;
        };
        let mut parents = headers.iter().filter(|pair| pair[0] == "traceparent");
        let Some(id) = parents
            .next()
            .and_then(|pair| pair[1].as_str())
            .and_then(trace_id)
        else {
            return;
        };
        if parents.next().is_some() {
            return;
        }
        let spans = self
            .traces
            .iter()
            .find(|(trace, _)| trace == id)
            .map(|(_, spans)| spans.as_slice())
            .unwrap_or_default();
        let context = json!(id);
        detail["trace_context"] = context;
        detail["spans"] = json!(spans);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TRACE: &str = "00112233445566778899aabbccddeeff";

    fn batch(span: Value) -> Value {
        json!({"resourceSpans":[{"resource":{"attributes":[{"key":"service.name","value":{"stringValue":"local-api"}}]},"scopeSpans":[{"spans":[span]}]}]})
    }
    fn sample() -> Value {
        json!({"traceId":TRACE,"spanId":"0123456789abcdef","startTimeUnixNano":"1000","endTimeUnixNano":1500,
            "name":"private query","attributes":[{"key":"db.system.name","value":{"stringValue":"postgresql"}},
                {"key":"db.operation.name","value":{"stringValue":"SELECT"}},
                {"key":"db.query.text","value":{"stringValue":"private query"}}]})
    }

    #[test]
    fn links_only_the_matching_context_and_discards_unstructured_values() {
        let mut traces = Traces::default();
        for _ in 0..2 {
            assert_eq!(traces.accept(&batch(sample())).unwrap(), json!({}));
        }
        let mut detail =
            json!({"request_headers":[["traceparent",format!("00-{TRACE}-1234567890123456-01")]]});
        traces.attach(&mut detail);
        assert_eq!(detail["trace_context"], TRACE);
        assert_eq!(detail["spans"].as_array().unwrap().len(), 1);
        assert_eq!(detail["spans"][0]["db"], "postgresql");
        assert_eq!(detail["spans"][0]["name"], "SELECT");
        assert!(!detail.to_string().contains("private"));
        let mut other = json!({"request_headers":[["traceparent","00-11112222333344445555666677778888-1111111111111111-00"]]});
        traces.attach(&mut other);
        assert_eq!(other["spans"], json!([]));
        for invalid in [
            "",
            "00-00000000000000000000000000000000-1234567890123456-01",
            "00-00112233445566778899aabbccddeeff-0000000000000000-01",
            "00-00112233445566778899aabbccddeeff-1234567890123456-01-extra",
        ] {
            assert!(trace_id(invalid).is_none());
        }
    }
    #[test]
    fn limits_memory_and_reports_rejected_spans() {
        let mut store = Traces::default();
        let mut item = sample();
        for id in 1..=SPAN_LIMIT + 1 {
            item["spanId"] = json!(format!("{id:016x}"));
            let response = store.accept(&batch(item.clone())).unwrap();
            if id > SPAN_LIMIT {
                assert_eq!(response["partialSuccess"]["rejectedSpans"], "1");
            }
        }
        assert_eq!(store.traces[0].1.len(), SPAN_LIMIT);
        for trace in 1..=TRACE_LIMIT {
            item["traceId"] = json!(format!("{trace:032x}"));
            store.accept(&batch(item.clone())).unwrap();
        }
        assert_eq!(store.traces.len(), TRACE_LIMIT);
        assert!(!store.traces.iter().any(|(id, _)| id == TRACE));
        item["endTimeUnixNano"] = json!(999);
        assert_eq!(
            store.accept(&batch(item)).unwrap()["partialSuccess"]["rejectedSpans"],
            "1"
        );
    }
}
