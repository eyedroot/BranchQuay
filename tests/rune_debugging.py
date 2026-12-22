"""Exercise folder previews and retained HTTP details with an isolated Rune profile."""

import http.client
import json
import socket
import ssl
import subprocess
import tempfile
import threading
from http.server import ThreadingHTTPServer
from pathlib import Path

from rune_live import PORT, Desktop, Upstream, api
from rune_workspace import enter, key

from desktop import check_ports, site_address, wait_until


def pick(app, path):
    app.call("input", event={"type": "file-dialog", "path": str(path)})
    app.expect("sheet-Import")


def register(app, root):
    app.tap("nav-settings")
    app.tap("settings-folders")
    assert not app.has("root-path") and not app.has("depth-2")
    app.tap("browse")
    pick(app, root)
    app.expect("import-add")
    assert not api("state")["roots"]
    app.tap("import-close")
    app.expect("sheet-Settings")
    app.tap("close-settings")
    app.tap("sidebar-add")
    app.call("input", event={"type": "file-dialog-cancel"})
    assert not app.has("sheet-Import") and not api("state")["roots"]
    key(app, "o", command=True)
    pick(app, root)
    app.expect("import-more")
    assert not api("state")["roots"]
    assert "checkout-api" in str(app.elements())
    assert "deeper-web" not in str(app.elements())
    app.tap("import-more")
    app.expect("import-add")
    assert "deeper-web" in str(app.elements())
    app.tap("import-close")
    assert not api("state")["roots"]
    app.tap("flow-choose-folder")
    pick(app, root)
    app.tap("import-more")
    app.tap("import-add")
    wait_until(lambda: api("state")["roots"], 10)
    state = api("state")
    assert state["roots"] == [{"depth": 3, "path": str(root)}]
    assert len(state["projects"]) == 2
    assert all(not s["running"] and not s["trusted"] for s in state["projects"])
    assert all(
        s["repository_path"] == s["checkout_path"] == str(root)
        for s in state["projects"]
    )
    app.tap("sidebar-add")
    pick(app, root)
    app.expect("import-settings")
    assert not app.has("import-add")
    app.tap("import-settings")
    app.expect("root-path")
    assert app.has("depth-3") and str(root) in str(app.elements())
    app.tap("close-settings")
    assert api("state")["roots"] == state["roots"]
    print(
        "Finder cancel, preview, deeper scan, registration and duplicate prevention passed"
    )
    return next(p for p in state["projects"] if p["name"] == "checkout-api")


TRACE_ID = "123456789abcdef0123456789abcdef0"


def post_trace(expected, marker=True):
    span = {
        "traceId": TRACE_ID,
        "spanId": "0011223344556677",
        "parentSpanId": "1111222233334444",
        "startTimeUnixNano": "1000000",
        "endTimeUnixNano": "21250000",
        "name": "unstructured-private-content",
        "attributes": [
            {"key": "db.system.name", "value": {"stringValue": "postgresql"}},
            {"key": "db.operation.name", "value": {"stringValue": "SELECT"}},
            {"key": "db.query.text", "value": {"stringValue": "private-query"}},
        ],
    }
    batch = {"resourceSpans": [{"scopeSpans": [{"spans": [span]}]}]}
    client = http.client.HTTPConnection("127.0.0.1", PORT, timeout=5)
    headers = {"Content-Type": "application/json"}
    if marker:
        headers["X-BranchQuay"] = "1"
    try:
        client.request("POST", "/v1/traces", json.dumps(batch), headers)
        reply = client.getresponse()
        assert reply.status == expected, reply.status
        if expected == 200:
            assert json.loads(reply.read()) == {}
    finally:
        client.close()


def toggle_tracing(app, enabled):
    app.tap("nav-settings")
    app.tap("settings-flow")
    app.tap("otlp-toggle")
    wait_until(lambda: api("state")["otlp"] == enabled, 5)
    app.tap("close-settings")


def debug(app, home, site):
    key(app, "k", command=True)
    app.expect("palette-input")
    entries = [
        el["key"].removeprefix("palette-")
        for el in app.elements()
        if el.get("key", "").startswith("palette-")
        and el["key"] not in ("palette-input", "palette-commands")
        and not el["key"].startswith("palette-command-")
    ]
    assert len(entries) == 2, entries
    key(app, "Down")
    key(app, "Enter")
    app.expect("project-inspector")
    expected = next(p for p in api("state")["projects"] if p["id"] == entries[1])
    assert any(
        el.get("key") == "open-project" and el.get("text") == expected["url"]
        for el in app.elements()
    )
    print("Quick search opened the second result with Down and Return")
    assert not api("state")["otlp"]
    post_trace(400)
    toggle_tracing(app, True)
    post_trace(400, marker=False)
    key(app, "k", command=True)
    app.expect("palette-input")
    enter(app, "checkout-api")
    key(app, "Enter")
    app.expect("project-inspector")
    app.tap("project-action")
    app.tap("confirm-trust")
    wait_until(lambda: any(p["running"] for p in api("state")["projects"]), 10)
    app.tap("capture")
    app.tap("prompt-confirm")
    wait_until(lambda: api("state")["capture"], 10)
    context = ssl.create_default_context(cafile=str(home / "ca.pem"))
    url = site_address(site, PORT)
    client = http.client.HTTPSConnection(
        "localhost", url.port or 443, timeout=10, context=context
    )

    def send(index):
        client.request(
            "POST",
            f"/orders/{index}",
            b'{"category":"widgets"}',
            {
                "Host": url.netloc,
                "Content-Type": "application/json",
                "traceparent": f"00-{TRACE_ID}-1111222233334444-01",
            },
        )
        response = client.getresponse()
        assert response.status == 201 and b"demo-product" in response.read()

    try:
        send(0)
        first = api("state")["events"][0]["id"]
        app.tap(f"request-{first}")
        app.tap("inspector-tab-6")
        app.expect("trace-waterfall")
        assert "postgresql" not in str(app.elements())
        post_trace(200)
        wait_until(lambda: "postgresql" in str(app.elements()), 5)
        details = api(f"traffic/{first}")
        assert details["trace_context"] == TRACE_ID
        assert len(details["spans"]) == 1
        assert "private-query" not in str(
            details
        ) and "unstructured-private-content" not in str(details)
        assert "20.25 ms" in str(app.elements())
        print("Opt-in OTLP JSON, required header, late spans and DB waterfall passed")
        app.tap("inspector-tab-4")
        app.expect("copy-body")
        app.tap("body-mode")
        assert "demo-product" in str(app.elements())
        app.tap("body-mode")
        app.tap("pin-request")
        app.expect("reveal-pin")
        app.tap("unpin-request")
        assert not app.has("reveal-pin")
        app.tap("pin-request")
        app.expect("reveal-pin")
        app.tap("toggle-feed")
        send(1)
        second = api("state")["events"][0]["id"]
        assert not app.has(f"request-{second}")
        app.tap("toggle-feed")
        app.tap(f"request-{second}")
        app.expect("pin-request")
        app.tap("inspector-tab-8")
        app.expect(f"inspect-{second}-Compare")
        assert "/orders/0" in str(app.elements()) and "/orders/1" in str(app.elements())
        app.tap("reveal-pin")
        app.expect(f"inspect-{first}-Overview")
        app.tap("inspector-tab-4")
        key(app, "f", command=True)
        app.expect("traffic-search")
        enter(app, "method:POST status:201 path:/orders/0")
        assert app.has(f"request-{first}") and not app.has(f"request-{second}")
        export = home.parent / "events.json"
        app.tap("export-traffic")
        app.call("input", event={"type": "file-dialog", "path": str(export)})
        wait_until(export.exists, 5)
        (row,) = json.loads(export.read_text())
        assert row["path"] == "/orders/0" and "response_body" not in row
        app.tap("toggle-search")
        print(
            "Body views, pin, pause, comparison, combined search and local export passed"
        )
        for i in range(2, 84):
            send(i)
        events = api("state")["events"]
        assert len(events) == 80 and all(e["id"] != first for e in events)
        app.expect("retained-detail")
        assert "demo-product" in str(app.elements())
        api("clear", {})
        send(84)
        wait_until(lambda: not app.has("retained-detail"), 10)
        assert not app.has("copy-body") and not app.has("reveal-pin")
        latest = api("state")["events"][0]["id"]
        assert api(f"traffic/{latest}")["spans"] == []
        toggle_tracing(app, False)
        post_trace(400)
        print("Rollover preserved the selected response. External clear discarded it.")
        app.expect(f"request-{latest}")
        app.tap("toggle-feed")
        for i in range(85, 170):
            send(i)
        newest = api("state")["events"][0]["id"]
        assert not app.has(f"request-{newest}")
        assert all(e["id"] != latest for e in api("state")["events"])
        app.tap(f"request-{latest}")
        app.expect("inspector-tab-4", 3)
        app.tap("inspector-tab-4")
        app.expect("retained-detail")
        assert "demo-product" in str(app.elements())
        app.tap("toggle-feed")
        app.expect(f"request-{newest}")
        assert "demo-product" in str(app.elements())
        api("clear", {})
        wait_until(lambda: not app.has("inspector"), 5)
        print(
            "An unselected paused request retained its body across rollover and resume"
        )
    finally:
        client.close()
        api("stop", {"id": site["id"]})


def failed_destinations(app, home):
    if app.has("reset-target"):
        app.tap("reset-target")
    app.tap("traffic-filter-0")
    offline = next(p for p in api("state")["projects"] if not p["trusted"])
    target = site_address(offline, PORT)
    context = ssl.create_default_context(cafile=str(home / "ca.pem"))
    port = target.port or 443
    for host, reason in [
        (target.netloc, "start_failed"),
        ("unregistered.localhost", "unknown_site"),
    ]:
        conn = http.client.HTTPSConnection("localhost", port, timeout=5, context=context)
        try:
            conn.request("GET", "/health", headers={"Host": host})
            response = conn.getresponse()
            assert response.status == 502
            response.read()
        finally:
            conn.close()
        event = api("state")["events"][0]
        assert event["request_host"] == host and event["proxy_error"] == reason
        app.expect(f"destination-{event['to']}")
        app.tap(f"request-{event['id']}")
        app.expect(f"inspect-{event['id']}-Overview")
        app.expect("proxy-failure")
        assert any(e.get("text") == f"https://{host}/health" for e in app.elements())
        if reason == "unknown_site":
            assert not app.has("copy-curl")
        app.tap("close-inspector")
    try:
        with socket.create_connection(("127.0.0.1", port), 5) as raw:
            with context.wrap_socket(raw, server_hostname="old-web.localhost"):
                raise AssertionError("An unregistered domain passed verification")
    except ssl.SSLCertVerificationError:
        pass
    wait_until(lambda: api("state")["events"][0].get("kind") == "tls", 5)
    event = api("state")["events"][0]
    app.tap("traffic-filter-4")
    app.tap(f"request-{event['id']}")
    app.expect(f"inspect-{event['id']}-Overview")
    app.expect("proxy-failure")
    assert not app.has("copy-curl") and not app.has("inspector-tabs")
    assert not app.has("pin-request")
    assert any(e.get("text") == event["request_host"] for e in app.elements())
    assert not any(p["running"] for p in api("state")["projects"])
    app.tap("close-inspector")
    key(app, "f", command=True)
    enter(app, "host:old-web type:tls")
    app.expect(f"request-{event['id']}")
    assert not app.has(f"request-{event['id']-1}")
    print("Blocked start, unregistered Host, TLS handshake, graph, details and host search passed")


def main():
    with tempfile.TemporaryDirectory() as work:
        home = Path(work).resolve() / "profile"
        root = home.parent / "Sample"
        api_dir = root / "apps" / "checkout-api"
        web_dir = root / "apps" / "nested" / "deeper-web"
        api_dir.mkdir(parents=True)
        web_dir.mkdir(parents=True)
        subprocess.run(["git", "init", "-q", "-b", "main", root], check=True)
        (web_dir / "index.html").write_text("Local")
        with ThreadingHTTPServer(("127.0.0.1", 0), Upstream) as server:
            (api_dir / "branchquay.toml").write_text(
                f'[services.checkout-api]\nruntime="external"\nport={server.server_port}\n'
            )
            app = Desktop(home)
            threading.Thread(target=server.serve_forever, daemon=True).start()
            try:
                app.call("hello")
                debug(app, home, register(app, root))
                failed_destinations(app, home)
            finally:
                app.close()
                server.shutdown()
        check_ports(PORT)


if __name__ == "__main__":
    main()
