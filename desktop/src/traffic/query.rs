use super::{Filter, endpoint, string, tcp};
use serde_json::Value;

pub(super) const SLOW_MS: u64 = 500;

fn contains(value: &str, needle: &str) -> bool {
    if needle.is_ascii() {
        value
            .as_bytes()
            .windows(needle.len())
            .any(|w| w.eq_ignore_ascii_case(needle.as_bytes()))
    } else {
        value.to_lowercase().contains(needle)
    }
}

fn duration(ms: u64, comparison: &str) -> bool {
    let (operator, value) = [">=", "<=", ">", "<", "="]
        .into_iter()
        .find_map(|op| comparison.strip_prefix(op).map(|v| (op, v)))
        .unwrap_or(("=", comparison));
    let (number, factor) = if let Some(value) = value.strip_suffix("ms") {
        (value, 1.)
    } else if let Some(value) = value.strip_suffix('s') {
        (value, 1000.)
    } else {
        (value, 1.)
    };
    let Ok(threshold) = number.parse::<f64>() else {
        return false;
    };
    if !threshold.is_finite() || threshold < 0. {
        return false;
    }
    let ms = ms as f64;
    let threshold = threshold * factor;
    match operator {
        ">" => ms > threshold,
        ">=" => ms >= threshold,
        "<" => ms < threshold,
        "<=" => ms <= threshold,
        _ => ms == threshold,
    }
}

fn term_matches(e: &Value, snapshot: &Value, term: &str) -> bool {
    let (key, value) = term.split_once(':').unwrap_or(("", term));
    if value.is_empty() {
        return false;
    }
    match key {
        "method" => string(e, key).eq_ignore_ascii_case(value),
        "path" => contains(string(e, key), value),
        "host" => contains(string(e, "request_host"), value),
        "from" | "to" => {
            contains(endpoint(e, key == "from", snapshot), value) || contains(string(e, key), value)
        }
        "status" => e[key].as_u64().is_some_and(|code| {
            if let Some(class) = value.strip_suffix("xx") {
                class.parse::<u64>().ok() == Some(code / 100)
            } else {
                value.parse::<u64>().ok() == Some(code)
            }
        }),
        "duration" => {
            !tcp(e)
                && e["complete"] == true
                && e["duration_ms"]
                    .as_u64()
                    .is_some_and(|ms| duration(ms, value))
        }
        "type" => match value {
            "http" => !tcp(e) && !super::tls(e),
            "tcp" => tcp(e),
            "db" => Filter::Database.accepts(e),
            _ => string(e, "protocol").eq_ignore_ascii_case(value),
        },
        "port" => e["port"]
            .as_u64()
            .is_some_and(|port| value.parse::<u64>().ok() == Some(port)),
        _ => {
            [
                "method",
                "path",
                "protocol",
                "source_name",
                "target_name",
                "request_host",
            ]
            .iter()
            .any(|k| contains(string(e, k), term))
                || ["status", "port"]
                    .iter()
                    .any(|k| e[k].as_u64().is_some_and(|v| v.to_string().contains(term)))
                || [true, false]
                    .into_iter()
                    .any(|source| contains(endpoint(e, source, snapshot), term))
        }
    }
}

pub(super) fn matches(e: &Value, snapshot: &Value, needle: &str) -> bool {
    needle
        .split_whitespace()
        .all(|term| term_matches(e, snapshot, term))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn combines_endpoint_method_status_and_duration_with_free_text() {
        let e = json!({"from":"c","to":"a","method":"POST","path":"/orders/10","status":503,"duration_ms":500,"complete":true});
        let snapshot =
            json!({"projects":[{"name":"Storefront","id":"c"},{"name":"Billing API","id":"a"}]});
        for q in [
            "",
            "POST orders",
            "status:5xx type:http from:store to:api",
            "path:/orders method:post duration:>=0.5s",
            "status:503 duration:<501ms",
        ] {
            assert!(matches(&e, &snapshot, q), "{q}");
        }
        for q in [
            "method:get",
            "duration:>500ms",
            "duration:NaN",
            "status:50",
            "type:tcp",
            "to:store",
            "status:",
        ] {
            assert!(!matches(&e, &snapshot, q), "{q}");
        }
    }
    #[test]
    fn finds_failed_request_by_original_host() {
        let e = json!({"request_host":"api.localhost:47832", "status":502, "method":"GET"});
        assert!(matches(
            &e,
            &Value::Null,
            "host:API.localhost:47832 status:5xx"
        ));
        assert!(matches(&e, &Value::Null, "api.localhost"));
        assert!(!matches(&e, &Value::Null, "host:other.localhost"));
    }
    #[test]
    fn database_connections_have_no_http_duration() {
        let e =
            json!({"kind":"tcp","protocol":"PostgreSQL","port":5432, "target_name":"데이터베이스"});
        assert!(matches(
            &e,
            &Value::Null,
            "type:db type:tcp port:5432 to:데이터"
        ));
        assert!(!matches(&e, &Value::Null, "duration:0ms"));
    }
}
