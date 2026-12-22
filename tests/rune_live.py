"""Drive the Rune preview through its own input channel and check the live engine."""

import http.client
import json
import os
import re
import select
import socket
import ssl
import subprocess
import sys
import tempfile
import threading
from functools import partial
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from desktop import PORT as DEFAULT_PORT
from desktop import api as engine_api
from desktop import check_ports, site_address, start_managed_process, wait_until

PORT = int(os.getenv("BRANCHQUAY_PREVIEW_PORT", DEFAULT_PORT))
api = partial(engine_api, port=PORT)

BINARY = Path(
    sys.argv[1] if len(sys.argv) > 1 else "target/debug/branchquay-desktop"
).resolve()


class Desktop:
    def __init__(self, home):
        check_ports(PORT)
        self.sequence = 0
        self.process = subprocess.Popen(
            [BINARY, "--inspect-socket", "stdin", "--realtime", "--duration", "180"],
            env=dict(os.environ, BRANCHQUAY_HOME=str(home)),
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
        )

    def call(self, method, **params):
        self.sequence += 1
        message = {
            "jsonrpc": "2.0",
            "id": self.sequence,
            "method": method,
            "params": params,
        }
        self.process.stdin.write((json.dumps(message) + "\n").encode())
        self.process.stdin.flush()
        while True:
            if not select.select([self.process.stdout], [], [], 15)[0]:
                raise TimeoutError(
                    f"{method} timed out. Build with --features preview."
                )
            line = self.process.stdout.readline()
            if not line:
                raise RuntimeError(f"Desktop exited during {method}")
            if not line.startswith(b"{"):
                continue
            reply = json.loads(line)
            if reply.get("id") == self.sequence:
                if "error" in reply:
                    raise RuntimeError(f"{method} failed ({reply['error']['code']})")
                return reply["result"]

    def elements(self):
        result = self.call("tree")
        return result.get("tree", result)["elements"]

    def has(self, key):
        return any(el.get("key") == key for el in self.elements())

    def expect(self, key, timeout=12):
        wait_until(lambda: self.has(key), timeout)

    def tap(self, key):
        self.expect(key)
        self.call("input", event={"type": "tap", "key": key})

    def close(self):
        if self.process.poll() is None:
            try:
                self.call("quit", confirm=True)
                assert self.process.wait(timeout=30) == 0
            finally:
                if self.process.poll() is None:
                    self.process.terminate()
                    self.process.wait(timeout=15)


class Upstream(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_POST(self):
        assert b"widgets" in self.rfile.read(int(self.headers["Content-Length"]))
        content = b'{"items":[{"name":"demo-product"}],"count":1}'
        self.send_response(201)
        self.send_header("Content-Type", "application/json")
        self.send_header("X-Response-Demo", "order-saved")
        self.send_header("Set-Cookie", "cart=bq-example-cart; HttpOnly")
        self.send_header("Content-Length", str(len(content)))
        self.end_headers()
        self.wfile.write(content)

    def log_message(self, *args):
        pass


def exercise(app, home, folder):
    app.call("hello")
    assert (home / "ca.pem").exists()
    app.expect("flow-graph", 3)
    app.expect("requests")
    app.expect("flow-grid")
    for enabled in (False, True):
        app.tap("nav-settings")
        app.tap("settings-flow")
        app.tap("graph-grid-toggle")
        app.tap("close-settings")
        wait_until(lambda: app.has("flow-grid") == enabled, 5)
        assert json.loads((home / "desktop.json").read_text())["graph_grid"] == enabled
    app.tap("nav-settings")
    app.tap("settings-folders")
    app.tap("manual-folder")
    app.tap("root-path")
    app.call("input", event={"type": "type", "text": str(folder)})
    app.tap("depth-0")
    app.tap("add-root")
    wait_until(lambda: api("state")["roots"], 10)
    (project,) = api("state")["projects"]
    assert not project["trusted"]
    app.tap("project-" + project["id"])
    app.expect("flow-graph")
    app.expect("project-inspector")
    app.tap("keep-" + project["id"])
    wait_until(lambda: api("state")["projects"][0]["idle_override"] == 0, 10)
    assert not api("state")["projects"][0]["trusted"]
    app.tap("keep-" + project["id"])
    wait_until(lambda: api("state")["projects"][0]["idle_override"] is None, 10)
    app.tap("project-action")
    app.tap("confirm-trust")
    wait_until(lambda: api("state")["projects"][0]["running"], 10)
    app.tap("open-log")
    app.expect("log-text")
    app.tap("close-log")
    app.tap("open-palette")
    app.expect("palette-" + project["id"])
    app.tap("palette-" + project["id"])
    app.expect("project-inspector")
    app.tap("capture")
    app.tap("prompt-confirm")
    wait_until(lambda: api("state")["capture"], 10)
    app.call("input", event={"focus": False})
    context = ssl.create_default_context(cafile=str(home / "ca.pem"))
    url = site_address(project, PORT)
    client = http.client.HTTPSConnection(
        "localhost", url.port or 443, timeout=10, context=context
    )
    try:
        client.request(
            "POST",
            "/v1/orders?kind=shop",
            b'{"category":"widgets"}',
            {
                "Content-Type": "application/json",
                "Cookie": "shop=bq-example-shop",
                "Host": url.netloc,
            },
        )
        response = client.getresponse()
        assert response.status == 201 and b"demo-product" in response.read()
    finally:
        client.close()
    wait_until(lambda: api("state")["events"], 10)
    event = api("state")["events"][0]
    app.expect(f"flow-{event['id']}", 6)
    app.expect(f"request-{event['id']}", 6)
    app.call("input", event={"focus": True})
    print(
        "Visible workspace received the HTTPS request and animated its route without focus"
    )
    detail = api(f"traffic/{event['id']}")
    assert detail["http_version"] == "HTTP/1.1"
    assert 0 <= detail["wait_ms"] <= detail["duration_ms"]
    assert "bq-example" not in str(detail)
    app.tap(f"request-{event['id']}")
    app.expect(f"inspect-{event['id']}-Overview")
    overview = str(app.elements())
    assert "HTTP/1.1" in overview and "shop" in overview
    app.tap("inspector-tab-1")
    assert "order-saved" in str(app.elements())
    app.tap("inspector-tab-2")
    cookies = str(app.elements())
    assert "cart=" in cookies and "shop=" in cookies and "bq-example" not in cookies
    for tab, marker in [(4, "demo-product"), (3, "widgets")]:
        app.tap(f"inspector-tab-{tab}")
        app.expect("copy-body")
        assert marker in str(app.elements())
    app.tap(f"request-{event['id']}")
    app.expect("project-inspector")
    assert not app.has("inspector")
    app.tap("clear")
    app.tap("prompt-confirm")
    wait_until(lambda: not api("state")["events"], 10)
    if not app.has("project-inspector"):
        app.tap("project-" + project["id"])
    app.tap("project-action")
    wait_until(lambda: not api("state")["projects"][0]["running"], 10)
    print(
        "Rune folder selection, trust, start, HTTPS capture, details, clear and stop passed"
    )


def docker(*args):
    return subprocess.check_output(["docker", *args], text=True, timeout=40).strip()


def redis(app):
    app.tap("nav-services")
    app.tap("catalog-redis")
    app.tap("service-create")
    app.expect("service-toggle", 40)
    (instance,) = api("services")["instances"]
    key = instance["id"]
    assert instance["kind"] == "redis" and instance["status"] == "running"

    def requires_auth():
        try:
            with socket.create_connection(("127.0.0.1", instance["port"]), 2) as conn:
                conn.sendall(b"PING\r\n")
                return b"NOAUTH" in conn.recv(128)
        except OSError:
            return False

    wait_until(requires_auth, 15)
    app.tap("show-credentials")
    app.expect("copy-password")
    app.tap("hide-credentials")
    assert not app.has("copy-password")
    for expected in ["stopped", "running"]:
        app.tap("service-toggle")
        app.expect("service-toggle", 30)
        assert api("services")["instances"][0]["status"] == expected
    app.tap("service-remove")
    app.tap("service-confirm-remove")
    app.expect("restore-" + key, 30)
    app.tap("restore-" + key)
    app.expect("service-" + key, 30)
    assert any(
        i["id"] == key and i["status"] == "running"
        for i in api("services")["instances"]
    )
    app.tap("close-services")
    app.tap(f"backing-{key}")
    app.tap("open-log")
    wait_until(lambda: "Ready to accept connections" in str(app.elements()), 15)
    app.tap("close-log")
    app.tap("close-project")
    print(
        "Rune Redis creation, authentication, hiding credentials, stop, start, archive, restore and sidebar logs passed"
    )


def direct(app, home):
    (redis_instance,) = api("services")["instances"]
    assert redis_instance["kind"] == "redis"
    assert re.fullmatch(r"branchquay-net-[a-f0-9]{40}", redis_instance["network"])
    folder = home.parent / "link-test"
    folder.mkdir()
    with socket.socket() as port:
        port.bind(("127.0.0.1", 0))
        published = port.getsockname()[1]
    (folder / "compose.yaml").write_text(f"""
services:
  client:
    image: busybox:latest
    init: true
    pull_policy: never
    command: ["httpd", "-f", "-p", "8080"]
    ports: ["127.0.0.1:{published}:8080"]
    networks: [cache]
networks:
  cache:
    external: true
    name: {redis_instance["network"]}
""")
    api("add", {"path": str(folder), "depth": 0})
    project = next(p for p in api("state")["projects"] if p["path"] == str(folder))
    stack = f"branchquay-{project['id']}-{app.process.pid}"

    def compose(*args):
        return subprocess.check_output(
            ["docker", "compose", "-p", stack, *args], cwd=folder, text=True, timeout=30
        )

    def redis_link():
        return next(
            (
                e
                for e in api("state")["events"]
                if e.get("kind") == "tcp" and e["port"] == 6379
            ),
            None,
        )

    try:
        api("trust", {"id": project["id"]})
        api("start", {"id": project["id"]})
        wait_until(lambda: len(api("state")["containers"]) >= 2, 30)
        app.expect("flow-graph")
        result = compose(
            "exec",
            "-T",
            "client",
            "sh",
            "-c",
            r'printf "PING\r\n" | nc -w 2 redis 6379',
        )
        assert "NOAUTH" in result
        wait_until(redis_link, 15)
        event = redis_link()
        app.tap(f"edge-{project['id']}-service:{redis_instance['id']}")
        app.tap("traffic-filter-2")
        app.tap(f"request-{event['id']}")
        app.expect(f"inspect-{event['id']}-Overview")
        visible = str(app.elements())
        assert all(
            str(event[k]) in visible
            for k in ("source_ip", "target_ip", "source_port", "port")
        )
        assert "copy-curl" not in visible
        print("Direct Redis connection, database filter and endpoint details passed")
    finally:
        try:
            api("stop", {"id": project["id"]})
        finally:
            compose("down", "--volumes")


def cleanup(home):
    registry = home / "instances.json"
    if not registry.exists():
        return
    for entry in json.loads(registry.read_text()):
        identifier = entry["id"]
        assert re.fullmatch("[a-f0-9]{40}", identifier)
        label = "label=io.branchquay.instance=" + identifier
        for cid in docker("ps", "-a", "-q", "--filter", label).split():
            docker("stop", cid)
            docker("rm", cid)
        for kind, prefix in [
            ("network", "branchquay-net-"),
            ("volume", "branchquay-data-"),
        ]:
            for name in docker(
                kind, "ls", "--filter", label, "--format", "{{.Name}}"
            ).split():
                assert name == prefix + identifier
                docker(kind, "rm", name)


def main():
    test_redis = os.getenv("TEST_REDIS") == "1"
    test_direct = test_redis and os.getenv("TEST_SERVICE_TRAFFIC") == "1"
    if test_direct:
        docker("image", "inspect", "busybox:latest", "--format", "{{.Id}}")
    if test_redis:
        docker("image", "inspect", "redis:7-alpine", "--format", "{{.Id}}")
    with tempfile.TemporaryDirectory() as work:
        home = Path(work).resolve() / "profile"
        folder = home.parent / "Sample"
        folder.mkdir()
        with ThreadingHTTPServer(("127.0.0.1", 0), Upstream) as server:
            (folder / "branchquay.toml").write_text(
                f'[services.api]\nruntime="external"\nport={server.server_port}\n'
            )
            app = Desktop(home)
            threading.Thread(target=server.serve_forever, daemon=True).start()
            try:
                exercise(app, home, folder)
                if test_redis:
                    redis(app)
                if test_direct:
                    direct(app, home)
                stopped = start_managed_process(home.parent / "Worker", api)
            finally:
                try:
                    app.close()
                finally:
                    server.shutdown()
                    if test_redis:
                        cleanup(home)
            assert stopped.exists(), "The managed process did not receive SIGTERM"
            check_ports(PORT)
            print("Rune quit stopped the managed process and released both ports")


if __name__ == "__main__":
    main()
