use http_body_util::{combinators::UnsyncBoxBody, BodyExt};
use hyper::{
    body::{Body, Bytes, Frame, Incoming},
    header::HeaderMap,
    Request, Response,
};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    pin::Pin,
    sync::{Arc, Mutex},
    task::{Context, Poll},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

const LIMIT: usize = 16 * 1024;
const EVENTS: usize = 80;
const MAX_EVENTS: usize = 300;
struct Store {
    next: u64,
    capture: bool,
    rows: VecDeque<Entry>,
    limit: usize,
}
impl Default for Store {
    fn default() -> Self {
        Self {
            next: 0,
            capture: false,
            rows: VecDeque::new(),
            limit: EVENTS,
        }
    }
}
enum Entry {
    Http(Arc<Mutex<Row>>),
    Connection(Value),
}
#[derive(Clone)]
pub struct Traffic(Arc<Mutex<Store>>, tokio::sync::watch::Sender<u64>);
/// Holds the HTTP rows of one desktop view, even after they leave the live history.
/// Replace these references with the displayed list and discard them when history is cleared.
#[derive(Default)]
pub struct DisplayedRequests(Vec<(u64, Arc<Mutex<Row>>)>);

impl DisplayedRequests {
    pub fn detail(&self, id: u64) -> Option<Value> {
        self.0
            .iter()
            .find(|(row_id, _)| *row_id == id)
            .map(|(_, row)| row.lock().unwrap().detail())
    }
}

struct Payload {
    bytes: u64,
    content_type: String,
    content: Vec<u8>,
    preview: Option<String>,
    truncated: bool,
    complete: bool,
    capture: bool,
}
impl Payload {
    fn new(headers: &HeaderMap, capture: bool) -> Self {
        Self {
            bytes: 0,
            content_type: headers
                .get("content-type")
                .and_then(|v| v.to_str().ok())
                .unwrap_or("")
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase(),
            content: Vec::new(),
            preview: None,
            truncated: false,
            complete: false,
            capture: capture && !headers.contains_key("content-encoding"),
        }
    }
    fn feed(&mut self, bytes: &[u8]) {
        self.bytes = self.bytes.saturating_add(bytes.len() as u64);
        if self.capture
            && !self.truncated
            && (self.content_type == "application/json"
                || self.content_type == "application/x-www-form-urlencoded")
        {
            if self.content.len() + bytes.len() <= LIMIT {
                self.content.extend_from_slice(bytes)
            } else {
                self.content.clear();
                self.truncated = true;
            }
        }
    }
    fn finish(&mut self) {
        self.complete = true;
        self.preview = self.body();
        if self.preview.as_ref().is_some_and(|s| s.len() > LIMIT) {
            self.truncated = true;
            self.preview = None;
        }
        self.content = Vec::new();
    }
    fn body(&self) -> Option<String> {
        if !self.capture || !self.complete || self.truncated {
            return None;
        }
        if self.content_type == "application/json" {
            let mut v: Value = serde_json::from_slice(&self.content).ok()?;
            redact_json(&mut v);
            Some(v.to_string())
        } else if self.content_type == "application/x-www-form-urlencoded" {
            let text = std::str::from_utf8(&self.content).ok()?;
            serde_json::to_string(&pairs(text)).ok()
        } else {
            None
        }
    }
}
struct Row {
    id: u64,
    from: String,
    to: String,
    request_host: String,
    request_scheme: &'static str,
    proxy_error: Option<&'static str>,
    method: String,
    path: String,
    query: Vec<(String, String)>,
    status: Option<u16>,
    at: u128,
    started: Instant,
    duration_ms: u128,
    wait_ms: Option<u128>,
    http_version: Option<hyper::Version>,
    request_headers: Vec<(String, String)>,
    response_headers: Vec<(String, String)>,
    request: Payload,
    response: Payload,
    error: Option<String>,
}
impl Row {
    fn summary(&self) -> Value {
        json!({
            "id":self.id, "request_host":self.request_host, "request_scheme":self.request_scheme,
            "proxy_error":self.proxy_error, "from":self.from, "to":self.to,
            "method":self.method, "path":self.path, "status":self.status,
            "at":self.at, "duration_ms":self.duration_ms,
            "request_bytes":self.request.bytes, "response_bytes":self.response.bytes,
            "complete":self.response.complete,
        })
    }
    fn detail(&self) -> Value {
        let mut v = self.summary();
        v["query"] = json!(self.query);
        v["wait_ms"] = json!(self.wait_ms);
        v["http_version"] = json!(self.http_version.map(|version| format!("{version:?}")));
        v["request_headers"] = json!(self.request_headers);
        v["response_headers"] = json!(self.response_headers);
        v["request_body"] = json!(self.request.preview);
        v["response_body"] = json!(self.response.preview);
        v["request_truncated"] = json!(self.request.truncated);
        v["response_truncated"] = json!(self.response.truncated);
        v["error"] = json!(self.error);
        v
    }
}
fn sensitive(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        "authorization",
        "cookie",
        "token",
        "secret",
        "password",
        "passwd",
        "api-key",
        "api_key",
        "apikey",
        "credential",
        "session",
        "key",
        "jwt",
        "signature",
        "csrf",
        "auth",
        "pwd",
        "code",
        "otp",
        "bearer",
        "private",
        "pin",
        "refresh",
        "access-key",
    ]
    .iter()
    .any(|w| n.contains(w))
}
fn scrub(text: &str) -> String {
    if let Some((base, _)) = text.split_once('?') {
        return format!("{base}?[redacted]");
    }
    if text.to_ascii_lowercase().contains("bearer ") || text.contains("://") && text.contains('@') {
        return "[redacted]".into();
    }
    text.to_owned()
}
fn redact_json(value: &mut Value) {
    match value {
        Value::Object(o) => {
            for (k, v) in o {
                if sensitive(k) {
                    *v = json!("[redacted]")
                } else {
                    redact_json(v)
                }
            }
        }
        Value::Array(a) => {
            for v in a {
                redact_json(v)
            }
        }
        Value::String(s) => *s = scrub(s),
        _ => {}
    }
}
fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(a), Some(b)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            ) {
                let v = (a * 16 + b) as u8;
                out.push(v);
                i += 3;
                continue;
            }
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn pairs(text: &str) -> Vec<(String, String)> {
    text.split('&')
        .filter(|p| !p.is_empty())
        .take(128)
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            let k = decode(k);
            let v = if sensitive(&k) {
                "[redacted]".into()
            } else {
                scrub(&decode(v))
            };
            (k, v)
        })
        .collect()
}
fn headers(map: &HeaderMap) -> Vec<(String, String)> {
    map.iter()
        .take(100)
        .map(|(name, value)| {
            let key = name.as_str().to_string();
            let value = if sensitive(&key) {
                if key == "cookie" {
                    value
                        .to_str()
                        .unwrap_or("")
                        .split(';')
                        .filter_map(|v| v.trim().split_once('='))
                        .map(|(k, _)| format!("{}=[redacted]", k.trim()))
                        .collect::<Vec<_>>()
                        .join("; ")
                } else if key == "set-cookie" {
                    format!(
                        "{}=[redacted]",
                        value
                            .to_str()
                            .unwrap_or("")
                            .split('=')
                            .next()
                            .unwrap_or("cookie")
                    )
                } else {
                    "[redacted]".into()
                }
            } else {
                value
                    .to_str()
                    .unwrap_or("[binary]")
                    .chars()
                    .take(1024)
                    .collect()
            };
            (key, scrub(&value.chars().take(1024).collect::<String>()))
        })
        .collect()
}
impl Traffic {
    pub fn new(changes: tokio::sync::watch::Sender<u64>) -> Self {
        Self(Arc::new(Mutex::new(Store::default())), changes)
    }
    pub fn begin(
        &self,
        from: String,
        to: String,
        req: &Request<Incoming>,
        host: String,
        https: bool,
    ) -> Trace {
        let mut store = self.0.lock().unwrap();
        store.next = store.next.wrapping_add(1);
        let id = store.next;
        let capture = store.capture;
        let row = Arc::new(Mutex::new(Row {
            id,
            from,
            to,
            request_host: host,
            request_scheme: if https { "https" } else { "http" },
            proxy_error: None,
            method: req.method().to_string(),
            path: req.uri().path().chars().take(2048).collect(),
            query: pairs(req.uri().query().unwrap_or("")),
            status: None,
            at: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis(),
            started: Instant::now(),
            duration_ms: 0,
            wait_ms: None,
            http_version: None,
            request_headers: headers(req.headers()),
            response_headers: vec![],
            request: Payload::new(req.headers(), capture),
            response: Payload::new(&HeaderMap::new(), capture),
            error: None,
        }));
        store.rows.push_front(Entry::Http(row.clone()));
        let limit = store.limit;
        store.rows.truncate(limit);
        self.1.send_modify(|n| *n = n.wrapping_add(1));
        Trace(row, self.1.clone())
    }
    pub fn connection(&self, conn: crate::sockets::Connection) {
        self.record_connection(json!({
            "kind":"tcp", "from":conn.from.id, "to":conn.to.id,
            "source_name":conn.from.name, "target_name":conn.to.name,
            "source_project":conn.from.project, "target_project":conn.to.project,
            "source_ip":conn.source_ip, "target_ip":conn.target_ip,
            "method":"TCP", "protocol":conn.protocol,
            "source_port":conn.source_port, "port":conn.port, "state":conn.state,
        }));
    }
    pub fn tls_failure(&self, source: &str, host: String, target: String, port: u16) {
        self.record_connection(json!({
            "kind":"tls", "protocol":"TLS", "method":"TLS", "from":source,
            "to":target, "request_host":host, "proxy_error":"tls_handshake", "port":port,
        }));
    }
    fn record_connection(&self, mut record: Value) {
        let mut store = self.0.lock().unwrap();
        store.next = store.next.wrapping_add(1);
        record["id"] = json!(store.next);
        record["complete"] = Value::Bool(true);
        record["at"] = json!(SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis());
        store.rows.push_front(Entry::Connection(record));
        let limit = store.limit;
        store.rows.truncate(limit);
        self.1.send_modify(|n| *n = n.wrapping_add(1));
    }
    pub fn events(&self) -> Value {
        self.summaries(None)
    }
    pub fn displayed(&self) -> (Value, DisplayedRequests) {
        let mut displayed = DisplayedRequests::default();
        let events = self.summaries(Some(&mut displayed));
        (events, displayed)
    }
    fn summaries(&self, mut displayed: Option<&mut DisplayedRequests>) -> Value {
        let store = self.0.lock().unwrap();
        if let Some(displayed) = displayed.as_deref_mut() {
            displayed.0.reserve(store.rows.len());
        }
        Value::Array(
            store
                .rows
                .iter()
                .map(|entry| match entry {
                    Entry::Http(row) => {
                        let locked = row.lock().unwrap();
                        if let Some(displayed) = displayed.as_deref_mut() {
                            displayed.0.push((locked.id, row.clone()));
                        }
                        locked.summary()
                    }
                    Entry::Connection(record) => record.clone(),
                })
                .collect(),
        )
    }
    pub fn detail(&self, id: u64) -> Option<Value> {
        self.0
            .lock()
            .unwrap()
            .rows
            .iter()
            .find_map(|entry| match entry {
                Entry::Http(row) => {
                    let row = row.lock().unwrap();
                    (row.id == id).then(|| row.detail())
                }
                Entry::Connection(record) => (record["id"] == id).then(|| record.clone()),
            })
    }
    pub fn clear(&self) {
        self.0.lock().unwrap().rows.clear()
    }
    pub fn set_limit(&self, limit: usize) {
        let mut store = self.0.lock().unwrap();
        store.limit = limit.clamp(EVENTS, MAX_EVENTS);
        let limit = store.limit;
        let previous = store.rows.len();
        store.rows.truncate(limit);
        if store.rows.len() != previous {
            self.1.send_modify(|n| *n = n.wrapping_add(1));
        }
    }
    pub fn set_capture(&self, enabled: bool) {
        self.0.lock().unwrap().capture = enabled
    }
    pub fn capture(&self) -> bool {
        self.0.lock().unwrap().capture
    }
}
#[derive(Clone)]
pub struct Trace(Arc<Mutex<Row>>, tokio::sync::watch::Sender<u64>);
impl Trace {
    pub fn wrap_request(&self, body: Incoming) -> UnsyncBoxBody<Bytes, hyper::Error> {
        Observed {
            body,
            row: self.0.clone(),
            changes: self.1.clone(),
            response: false,
            ended: false,
        }
        .boxed_unsync()
    }
    pub fn response<B>(self, response: Response<B>) -> Response<UnsyncBoxBody<Bytes, hyper::Error>>
    where
        B: Body<Data = Bytes, Error = hyper::Error> + Unpin + Send + 'static,
    {
        let (parts, body) = response.into_parts();
        let ended = body.is_end_stream();
        {
            let mut r = self.0.lock().unwrap();
            r.wait_ms = Some(r.started.elapsed().as_millis());
            r.http_version = Some(parts.version);
            r.status = Some(parts.status.as_u16());
            r.response_headers = headers(&parts.headers);
            r.response = Payload::new(&parts.headers, r.request.capture);
            if ended {
                r.response.finish();
                r.duration_ms = r.started.elapsed().as_millis();
            }
        }
        self.1.send_modify(|n| *n = n.wrapping_add(1));
        Response::from_parts(
            parts,
            Observed {
                body,
                row: self.0,
                changes: self.1,
                response: true,
                ended,
            }
            .boxed_unsync(),
        )
    }
    pub fn proxy_fail(self, kind: &'static str, reason: &str) {
        self.finish_failure(502, Some(kind), reason);
    }
    pub fn fail(self, status: u16, reason: &str) {
        self.finish_failure(status, None, reason);
    }
    fn finish_failure(self, status: u16, kind: Option<&'static str>, reason: &str) {
        let mut r = self.0.lock().unwrap();
        r.proxy_error = kind;
        r.status = Some(status);
        r.error = Some(reason.into());
        r.response.complete = true;
        r.duration_ms = r.started.elapsed().as_millis();
        self.1.send_modify(|n| *n = n.wrapping_add(1));
    }
}
struct Observed<B: Body> {
    body: B,
    changes: tokio::sync::watch::Sender<u64>,
    row: Arc<Mutex<Row>>,
    response: bool,
    ended: bool,
}
impl<B> Body for Observed<B>
where
    B: Body<Data = Bytes, Error = hyper::Error> + Unpin,
{
    type Data = Bytes;
    type Error = hyper::Error;
    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, hyper::Error>>> {
        let result = Pin::new(&mut self.body).poll_frame(cx);
        match &result {
            Poll::Ready(Some(Ok(frame))) => {
                if let Some(bytes) = frame.data_ref() {
                    let mut row = self.row.lock().unwrap();
                    let p = if self.response {
                        &mut row.response
                    } else {
                        &mut row.request
                    };
                    p.feed(bytes)
                }
            }
            Poll::Ready(None) => {
                self.ended = true;
                let mut row = self.row.lock().unwrap();
                if self.response {
                    row.response.finish();
                    row.duration_ms = row.started.elapsed().as_millis()
                } else {
                    row.request.finish()
                }
                drop(row);
                self.changes.send_modify(|n| *n = n.wrapping_add(1));
            }
            Poll::Ready(Some(Err(_))) => {
                let mut row = self.row.lock().unwrap();
                row.error = Some("Stream interrupted".into());
                drop(row);
                self.changes.send_modify(|n| *n = n.wrapping_add(1));
            }
            _ => {}
        }
        result
    }
    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }
    fn size_hint(&self) -> hyper::body::SizeHint {
        self.body.size_hint()
    }
}
impl<B: Body> Drop for Observed<B> {
    fn drop(&mut self) {
        if !self.ended {
            let mut row = self.row.lock().unwrap();
            if self.body.is_end_stream() {
                if self.response {
                    row.response.finish();
                    row.duration_ms = row.started.elapsed().as_millis()
                } else {
                    row.request.finish()
                }
            } else if self.response {
                row.response.truncated = true;
                row.response.finish();
                row.error = Some("Stream interrupted".into());
                row.duration_ms = row.started.elapsed().as_millis();
            }
            drop(row);
            self.changes.send_modify(|n| *n = n.wrapping_add(1));
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn limit_changes_trim_both_kinds_and_keep_details_in_sync() {
        let (tx, mut rx) = tokio::sync::watch::channel(0);
        let traffic = Traffic::new(tx);
        assert_eq!(traffic.0.lock().unwrap().limit, 80);
        traffic.set_limit(500);
        assert_eq!(traffic.0.lock().unwrap().limit, 300);
        {
            let mut store = traffic.0.lock().unwrap();
            for id in 1..=300 {
                let entry = if id % 2 == 0 {
                    Entry::Connection(json!({"id":id,"kind":"tcp"}))
                } else {
                    Entry::Http(Arc::new(Mutex::new(Row {
                        id,
                        from: "source".into(),
                        to: "target".into(),
                        request_host: "target.localhost".into(),
                        request_scheme: "https",
                        proxy_error: None,
                        method: "GET".into(),
                        path: "/".into(),
                        query: vec![],
                        status: Some(200),
                        at: 0,
                        started: Instant::now(),
                        duration_ms: 0,
                        wait_ms: None,
                        http_version: None,
                        request_headers: vec![],
                        response_headers: vec![],
                        request: Payload::new(&HeaderMap::new(), false),
                        response: Payload::new(&HeaderMap::new(), false),
                        error: None,
                    })))
                };
                store.rows.push_front(entry);
            }
        }
        let (events, displayed) = traffic.displayed();
        assert_eq!(events, traffic.events());
        assert_eq!(displayed.0.len(), 150);
        assert_eq!(displayed.detail(1).unwrap()["id"], 1);
        assert!(displayed.detail(2).is_none());
        traffic.set_limit(200);
        assert!(traffic.detail(1).is_none());
        assert_eq!(displayed.detail(1).unwrap()["id"], 1);
        assert_eq!(traffic.events().as_array().unwrap().len(), 200);
        assert!(traffic.detail(101).is_some());
        assert!(traffic.detail(100).is_none());
        assert!(rx.has_changed().unwrap());
        rx.borrow_and_update();
        traffic.set_limit(0);
        assert_eq!(traffic.events().as_array().unwrap().len(), 80);
        assert!(traffic.detail(221).is_some());
        assert!(traffic.detail(220).is_none());
        assert!(rx.has_changed().unwrap());
    }
    #[test]
    fn private_values_are_hidden() {
        let mut v = json!({"password":"abc","nested":[{"api_key":"abc","name":"ok"}]});
        redact_json(&mut v);
        assert_eq!(v["password"], "[redacted]");
        assert_eq!(v["nested"][0]["api_key"], "[redacted]");
        assert_eq!(pairs("access%5ftoken=abc&name=ok")[0].1, "[redacted]");
        let mut h = HeaderMap::new();
        h.insert("cookie", "session=abc; theme=dark".parse().unwrap());
        assert_eq!(headers(&h)[0].1, "session=[redacted]; theme=[redacted]");
    }
    #[test]
    fn incomplete_large_and_invalid_bodies_are_never_shown() {
        let mut h = HeaderMap::new();
        h.insert("content-type", "application/json".parse().unwrap());
        let mut p = Payload::new(&h, true);
        p.feed(b"{\"token\":\"secret\"}");
        assert!(p.body().is_none());
        p.complete = true;
        assert!(!p.body().unwrap().contains("secret"));
        p.feed(&vec![0; LIMIT]);
        assert!(p.truncated);
        assert!(p.body().is_none());
        let mut bad = Payload::new(&h, true);
        bad.feed(b"{bad}");
        bad.complete = true;
        assert!(bad.body().is_none());
    }
}
