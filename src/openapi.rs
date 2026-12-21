use crate::{server::Reply, traffic::Trace};
use anyhow::Result;
use http_body_util::{BodyExt, Full};
use hyper::{
    body::{Body, Bytes, Frame, Incoming},
    header::{self, HeaderMap, HeaderValue},
    Method, Request, Response, StatusCode,
};
use serde_json::{json, value::RawValue, Value};
use std::{
    collections::BTreeMap,
    pin::Pin,
    task::{Context, Poll},
    time::Duration,
};

const MAX_DOCUMENT: usize = 4 * 1024 * 1024;
static DOCUMENT_SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);

fn no_transform(headers: &HeaderMap) -> bool {
    headers.get_all(header::CACHE_CONTROL).iter().any(|v| {
        v.to_str().is_ok_and(|s| {
            s.split(',')
                .any(|part| part.trim().eq_ignore_ascii_case("no-transform"))
        })
    })
}

fn document_name(name: &str) -> bool {
    [
        "openapi",
        "swagger",
        "api-docs",
        "openapi.json",
        "swagger.json",
        "api-docs.json",
    ]
    .iter()
    .any(|known| name.eq_ignore_ascii_case(known))
}

fn specification_media_type(mime: &str) -> bool {
    mime.eq_ignore_ascii_case("application/vnd.oai.openapi+json")
        || mime.eq_ignore_ascii_case("application/vnd.swagger+json")
}

fn requests_specification(headers: &HeaderMap) -> bool {
    let mut json = false;
    let mut yaml = false;
    let mut wildcard = false;
    let mut count = 0;
    for accept in headers
        .get_all(header::ACCEPT)
        .iter()
        .filter_map(|value| value.to_str().ok())
    {
        for part in accept.split(',') {
            let mime = part.split(';').next().unwrap_or_default().trim();
            count += 1;
            if specification_media_type(mime) {
                return true;
            }
            json |= mime.eq_ignore_ascii_case("application/json");
            wildcard |= mime == "*/*";
            yaml |= mime.eq_ignore_ascii_case("application/yaml")
                || mime.eq_ignore_ascii_case("application/x-yaml");
        }
    }
    // Swagger UI also uses JSON plus a wildcard for same-origin definition fetches.
    json && (yaml
        || (count == 2
            && wildcard
            && headers
                .get("sec-fetch-site")
                .is_some_and(|v| v == "same-origin")))
}

pub(super) fn candidate<B>(req: &Request<B>) -> bool {
    if req.method() != Method::GET
        || req.headers().contains_key(header::UPGRADE)
        || req.headers().contains_key(header::RANGE)
        || no_transform(req.headers())
    {
        return false;
    }
    let uri = req.uri();
    let path = uri.path().trim_end_matches('/');
    let name = path.rsplit('/').next().unwrap_or_default();
    document_name(name)
        || path
            .split('/')
            .any(|part| part == "api-docs" || part == "openapi" || part == "swagger")
            && (name.ends_with(".json") || !name.contains('.'))
        || uri.query().is_some_and(|query| {
            query.split('&').any(|pair| {
                let value = pair.split_once('=').map_or(pair, |(_, v)| v);
                value.ends_with(".json") && document_name(value)
            })
        })
        || requests_specification(req.headers())
}

pub(super) fn prepare(headers: &mut HeaderMap) {
    headers.insert(
        header::ACCEPT_ENCODING,
        HeaderValue::from_static("identity"),
    );
    headers.remove(header::IF_NONE_MATCH);
    headers.remove(header::IF_MODIFIED_SINCE);
}

fn eligible(response: &Response<Incoming>) -> bool {
    let headers = response.headers();
    response.status() == StatusCode::OK
        && !headers.contains_key(header::CONTENT_RANGE)
        && !no_transform(headers)
        && headers
            .get(header::CONTENT_ENCODING)
            .is_none_or(|v| v == "identity")
        && response
            .body()
            .size_hint()
            .upper()
            .is_none_or(|n| n <= MAX_DOCUMENT as u64)
        && headers
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| {
                let mime = v.split(';').next().unwrap_or_default().trim();
                mime.eq_ignore_ascii_case("application/json") || specification_media_type(mime)
            })
}

// An upstream may stream a document without a size. Replay everything read so far
// before returning to normal streaming if it grows too large, stalls or has trailers.
struct Replay {
    prefix: Option<Bytes>,
    pending: Option<Frame<Bytes>>,
    tail: Incoming,
}

impl Body for Replay {
    type Data = Bytes;
    type Error = hyper::Error;

    fn is_end_stream(&self) -> bool {
        self.prefix.is_none() && self.pending.is_none() && self.tail.is_end_stream()
    }

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, hyper::Error>>> {
        if let Some(bytes) = self.prefix.take() {
            return Poll::Ready(Some(Ok(Frame::data(bytes))));
        }
        if let Some(frame) = self.pending.take() {
            return Poll::Ready(Some(Ok(frame)));
        }
        Pin::new(&mut self.tail).poll_frame(cx)
    }
}

pub(super) async fn respond(
    response: Response<Incoming>,
    trace: Trace,
    authority: &str,
    tls: bool,
) -> Result<Reply> {
    if !eligible(&response) {
        return Ok(trace.response(response));
    }
    let _permit = DOCUMENT_SLOTS.acquire().await?;
    let (mut parts, mut body) = response.into_parts();
    let mut input = Vec::with_capacity(body.size_hint().lower() as usize);
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    loop {
        let pending = match tokio::time::timeout_at(deadline, body.frame()).await {
            Ok(None) => break,
            Ok(Some(Ok(frame))) => {
                if let Some(bytes) = frame
                    .data_ref()
                    .filter(|b| b.len() <= MAX_DOCUMENT - input.len())
                {
                    input.extend_from_slice(bytes);
                    continue;
                }
                Some(frame)
            }
            Ok(Some(Err(error))) => {
                trace.fail(502, "Upstream document interrupted");
                return Err(error.into());
            }
            Err(_) => None,
        };
        let replay = Replay {
            prefix: (!input.is_empty()).then(|| Bytes::from(input)),
            pending,
            tail: body,
        };
        return Ok(trace.response(Response::from_parts(parts, replay)));
    }
    let scheme = if tls { "https" } else { "http" };
    let authority = authority.to_owned();
    let (output, changed) =
        tokio::task::spawn_blocking(move || match localize(&input, scheme, &authority) {
            Some(bytes) => (bytes, true),
            None => (input, false),
        })
        .await?;
    if changed {
        for name in [
            "etag",
            "last-modified",
            "content-md5",
            "digest",
            "content-digest",
            "repr-digest",
            "accept-ranges",
            "transfer-encoding",
        ] {
            parts.headers.remove(name);
        }
        parts
            .headers
            .insert(header::CONTENT_LENGTH, HeaderValue::from(output.len()));
        parts
            .headers
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    let body = Full::new(Bytes::from(output)).map_err(|never| match never {});
    Ok(trace.response(Response::from_parts(parts, body)))
}

type Fields<'a> = BTreeMap<String, &'a RawValue>;

fn local_servers(value: &RawValue, origin: &str) -> Option<String> {
    let servers: Vec<&RawValue> = serde_json::from_str(value.get()).ok()?;
    let mut server: Value = match servers.first() {
        Some(first) => serde_json::from_str(first.get()).ok()?,
        None => json!({"url":"/"}),
    };
    let url = server["url"].as_str()?;
    let base = url.split(['?', '#']).next()?;
    let path = match base
        .split_once("://")
        .map(|(_, rest)| rest)
        .or_else(|| base.strip_prefix("//"))
    {
        Some(rest) => rest.find('/').map_or("", |pos| &rest[pos..]),
        None => base,
    };
    let path = path.trim_start_matches('/');
    let mut local = origin.to_owned();
    if !path.is_empty() {
        local.push('/');
        local.push_str(path);
    }
    if let Some(vars) = server.get_mut("variables").and_then(Value::as_object_mut) {
        vars.retain(|key, _| local.contains(&format!("{{{key}}}")));
    }
    server["url"] = Value::String(local);
    server["description"] = json!("BranchQuay");
    Some(json!([server]).to_string())
}

fn openapi_three(version: &RawValue) -> bool {
    let Ok(version) = serde_json::from_str::<&str>(version.get()) else {
        return false;
    };
    let mut parts = version.split('.');
    parts.next() == Some("3")
        && parts.next().is_some_and(|v| v.parse::<u16>().is_ok())
        && parts.next().is_some_and(|v| v.parse::<u16>().is_ok())
        && parts.next().is_none()
}

fn localize(input: &[u8], scheme: &str, authority: &str) -> Option<Vec<u8>> {
    let text = std::str::from_utf8(input).ok()?;
    let root: Fields = serde_json::from_str(text).ok()?;
    if !root.get("info")?.get().starts_with('{') {
        return None;
    }
    let v3 = match (root.get("openapi"), root.get("swagger")) {
        (Some(version), None) if openapi_three(version) => true,
        (None, Some(version)) if version.get() == "\"2.0\"" => false,
        _ => return None,
    };
    let paths: Fields = serde_json::from_str(root.get("paths")?.get()).ok()?;
    let origin = format!("{scheme}://{authority}");
    let mut edits = Vec::new();
    let mut added = Vec::new();
    if v3 {
        if let Some(servers) = root.get("servers") {
            edits.push((servers.get(), local_servers(servers, &origin)?));
        } else {
            added.push(format!(
                "\"servers\":{}",
                json!([{"url":origin,"description":"BranchQuay"}])
            ));
        }
    } else {
        for (key, value) in [("host", json!(authority)), ("schemes", json!([scheme]))] {
            if let Some(existing) = root.get(key) {
                edits.push((existing.get(), value.to_string()));
            } else {
                added.push(format!("\"{key}\":{value}"));
            }
        }
    }
    let mut reusable = Fields::new();
    if let Some(components) = root.get("components").filter(|_| v3) {
        let components: Fields = serde_json::from_str(components.get()).ok()?;
        if let Some(items) = components.get("pathItems") {
            reusable = serde_json::from_str(items.get()).ok()?;
        }
    }
    let paths = paths
        .into_iter()
        .filter_map(|(path, item)| path.starts_with('/').then_some(item));
    for item in paths.chain(reusable.into_values()) {
        let fields: Fields = serde_json::from_str(item.get()).ok()?;
        if v3 {
            if let Some(servers) = fields.get("servers") {
                edits.push((servers.get(), local_servers(servers, &origin)?));
            }
        }
        for (method, operation) in fields {
            if !matches!(
                method.as_str(),
                "get" | "post" | "put" | "delete" | "patch" | "options" | "head" | "trace"
            ) {
                continue;
            }
            let fields: Fields = serde_json::from_str(operation.get()).ok()?;
            if v3 {
                if let Some(servers) = fields.get("servers") {
                    edits.push((servers.get(), local_servers(servers, &origin)?));
                }
            } else if let Some(schemes) = fields.get("schemes") {
                edits.push((schemes.get(), json!([scheme]).to_string()));
            }
        }
    }
    // Borrowed RawValues point into the original document. Splice only routing fields
    // so schema numbers, examples and the order of operations survive byte-for-byte.
    edits.sort_unstable_by_key(|(raw, _)| raw.as_ptr());
    let mut output = Vec::with_capacity(input.len());
    let mut cursor = 0;
    if !added.is_empty() {
        cursor = text.find('{')? + 1;
        output.extend_from_slice(&input[..cursor]);
        output.extend_from_slice(added.join(",").as_bytes());
        output.push(b',');
    }
    for (raw, replacement) in edits {
        let start = (raw.as_ptr() as usize).checked_sub(input.as_ptr() as usize)?;
        output.extend_from_slice(input.get(cursor..start)?);
        output.extend_from_slice(replacement.as_bytes());
        cursor = start + raw.len();
    }
    output.extend_from_slice(input.get(cursor..)?);
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "widget.localhost:42987";
    const LOCAL: &str = "https://widget.localhost:42987";

    fn patched(doc: Value) -> Value {
        let bytes = localize(doc.to_string().as_bytes(), "https", HOST).unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    #[test]
    fn recognizes_docs_without_buffering_the_usual_api_requests() {
        let doc = |path: &str, accept: &str| {
            candidate(
                &Request::get(path)
                    .header("Accept", accept)
                    .body(())
                    .unwrap(),
            )
        };
        for path in [
            "/docs?api-docs.json",
            "/api/openapi.json",
            "/swagger/v1/swagger.json",
            "/v3/api-docs/orders",
            "/openapi/v2.json",
        ] {
            assert!(doc(path, "*/*"), "{path}");
        }
        assert!(doc("/custom/schema", "application/json, application/yaml"));
        let fetch = |accept| {
            candidate(
                &Request::get("/private/definition")
                    .header("Accept", accept)
                    .header("Sec-Fetch-Site", "same-origin")
                    .body(())
                    .unwrap(),
            )
        };
        assert!(fetch("application/json,*/*"));
        assert!(!doc("/api/orders", "application/json,*/*"));
        assert!(!fetch("application/json, text/plain, */*"));
        assert!(doc(
            "/custom/schema",
            "application/vnd.oai.openapi+json;version=3.1"
        ));
        assert!(!doc("/api/orders", "application/json, text/plain, */*"));
        assert!(!doc("/swagger/swagger-ui-bundle.js", "*/*"));
        assert!(!candidate(
            &Request::post("/openapi.json").body(()).unwrap()
        ));
        for (header, value) in [
            ("range", "bytes=0-20"),
            ("upgrade", "websocket"),
            ("cache-control", "private, No-Transform"),
        ] {
            assert!(!candidate(
                &Request::get("/openapi.json")
                    .header(header, value)
                    .body(())
                    .unwrap()
            ));
        }
    }

    #[test]
    fn keeps_server_base_paths_and_only_their_variables() {
        let result = patched(json!({
            "openapi": "3.1.0", "info": {"title":"Store","version":"1"},
            "servers":[
                {"url":"{protocol}://{host}:{port}/v{version}/public",
                 "variables":{"protocol":{"default":"https"}, "host":{"default":"example.org"}, "port":{"default":"80"},
                              "version":{"default":"1","enum":["1","2"]}}},
                {"url":"https://other.example/api"}
            ],
            "paths":{
                "/pets":{"servers":[{"url":"//other.example/family"}], "get":{"servers":[{"url":"/special"}]}},
                "/orders":{"$ref":"#/components/pathItems/Orders"}
            },
            "components":{"pathItems":{"Orders":{"get":{"servers":[{"url":"https://orders.example/v2"}]}}}}
        }));
        let servers = result["servers"].as_array().unwrap();
        assert_eq!(servers.len(), 1);
        assert_eq!(servers[0]["url"], format!("{LOCAL}/v{{version}}/public"));
        assert_eq!(
            servers[0]["variables"],
            json!({"version":{"default":"1","enum":["1","2"]}})
        );
        let pets = &result["paths"]["/pets"];
        assert_eq!(pets["servers"][0]["url"], format!("{LOCAL}/family"));
        assert_eq!(pets["get"]["servers"][0]["url"], format!("{LOCAL}/special"));
        assert_eq!(
            result["components"]["pathItems"]["Orders"]["get"]["servers"][0]["url"],
            format!("{LOCAL}/v2")
        );
    }

    #[test]
    fn swagger_two_overrides_operation_schemes_and_keeps_base_path() {
        let doc = patched(json!({
            "swagger":"2.0","info":{"title":"Example","version":"1"},"basePath":"/v2",
            "paths":{"/users":{"get":{"schemes":["http"],"responses":{}}}}
        }));
        assert_eq!(doc["host"], HOST);
        assert_eq!(doc["schemes"], json!(["https"]));
        assert_eq!(doc["basePath"], "/v2");
        assert_eq!(doc["paths"]["/users"]["get"]["schemes"], json!(["https"]));
    }

    #[test]
    fn leaves_examples_urls_and_large_numbers_verbatim() {
        let input = r#"  {
          "openapi":"3.0.3","info":{"version":"1","title":"Demo"},
          "paths":{"/z":{"get":{"responses":{}}},"/a":{"get":{"responses":{}}}},
          "components":{"examples":{"demo":{"value":{"servers":[{"url":"https://example.org"}],"n":123456789012345678901234567890}}}}
        }"#;
        let bytes = localize(input.as_bytes(), "https", HOST).unwrap();
        let text = String::from_utf8(bytes).unwrap();
        assert!(text.ends_with(input.split_once('{').unwrap().1));
        let parsed: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["servers"][0]["url"], LOCAL);
    }

    #[test]
    fn rejects_unrelated_and_malformed_documents() {
        for doc in [
            r#"{"info":{},"paths":{},"openapi":"3.example"}"#,
            r#"{"info":{},"openapi":"3.0.0","paths":[]}"#,
            r#"{"info":{},"paths":{},"servers":[{"url":"/"}]}"#,
            r#"{"info":{},"paths":{},"swagger":"1.0"}"#,
            r#"{"openapi":"3.0.1","paths":{},"info":{},"servers":[{}]}"#,
            r#"{"openapi":"3.0.0","paths":{},"info":{},"swagger":"2.0"}"#,
        ] {
            assert!(localize(doc.as_bytes(), "http", HOST).is_none(), "{doc}");
        }
    }
}
