import http.client
import json
import os
import socket
import subprocess
import tempfile
import threading
from functools import partial
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from urllib.parse import urlsplit

from desktop import api as admin_request
from desktop import check_ports, wait_until

binary = Path(__file__).resolve().parents[1] / "target/debug/branchquay"
original = {
    "openapi": "3.0.3",
    "info": {"title": "Example", "version": "1"},
    "servers": [{"url": "https://remote.example/base"}],
    "paths": {
        "/echo": {
            "servers": [{"url": "https://remote.example/path"}],
            "post": {
                "servers": [{"url": "https://remote.example/operation"}],
                "responses": {"201": {"description": "Created"}},
            },
        }
    },
}
swagger = {
    "swagger": "2.0",
    "info": {"title": "Example", "version": "1"},
    "host": "remote.example",
    "schemes": ["https"],
    "basePath": "/base",
    "paths": {},
}
document = json.dumps(original).encode()
large = document + b" " * (4 * 1024 * 1024)


class Backend(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def do_GET(self):
        content_type = "application/json"
        if self.path == "/ordinary":
            body = b"ordinary bytes"
            content_type = "text/plain"
        elif self.path == "/openapi.json?invalid":
            body = b"{invalid"
        elif self.path == "/openapi.json?wrong":
            body = b'{"openapi":"3.0.3","message":"ordinary"}'
        elif self.path == "/swagger/v1/swagger.json":
            body = json.dumps(swagger).encode()
        elif self.path == "/swagger.json?large":
            body = large
        else:
            body = document
        self.send_response(200)
        self.send_header("Content-Type", content_type)
        self.send_header("ETag", '"upstream"')
        if self.path == "/openapi.json?fixed":
            self.send_header("Cache-Control", "private, no-transform")
        if self.path == "/openapi.json?revalidate":
            self.send_header("X-Seen-Encoding", self.headers.get("Accept-Encoding", ""))
            self.send_header("X-Seen-Validator", self.headers.get("If-None-Match", ""))
        if self.path in ("/swagger.json?chunked", "/swagger.json?large"):
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            for start in range(0, len(body), 16384):
                part = body[start : start + 16384]
                self.wfile.write(f"{len(part):x}\r\n".encode() + part + b"\r\n")
            self.wfile.write(b"0\r\n\r\n")
            return
        if self.path == "/v3/api-docs":
            self.send_header("Connection", "close")
        else:
            self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        result = json.dumps({"path": self.path, "body": json.loads(body)}).encode()
        self.send_response(201)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(result)))
        self.end_headers()
        self.wfile.write(result)

    def log_message(self, *args):
        pass


def free_port():
    while True:
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            port = sock.getsockname()[1]
        if port < 65535:
            try:
                check_ports(port)
                return port
            except OSError:
                continue


backend = ThreadingHTTPServer(("127.0.0.1", 0), Backend)
thread = threading.Thread(target=backend.serve_forever, daemon=True)
thread.start()
with tempfile.TemporaryDirectory() as temp:
    root = Path(temp)
    project = root / "project"
    project.mkdir()
    (project / "branchquay.toml").write_text(
        "".join(
            f'[services.{name}]\nruntime="external"\ndomain="{name}.localhost"\nport={backend.server_port}\n'
            for name in ("target", "preview")
        )
    )
    port = free_port()
    args = [binary, "--port", str(port)]
    env = dict(os.environ, BRANCHQUAY_HOME=str(root / "config"))
    process = subprocess.Popen(
        [*args, "serve", "--http"],
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )

    api = partial(admin_request, port=port)

    def proxy(method, path, body=None, headers=None):
        conn = http.client.HTTPConnection("127.0.0.1", port + 1, timeout=5)
        request_headers = {"Host": f"target.localhost:{port + 1}"}
        request_headers.update(headers or {})
        conn.request(method, path, body, request_headers)
        response = conn.getresponse()
        payload = response.read()
        result = response.status, response.headers, payload
        conn.close()
        return result

    try:

        def ready():
            if process.poll() is not None:
                raise RuntimeError("server exited")
            try:
                with socket.create_connection(("127.0.0.1", port), 0.1):
                    return True
            except OSError:
                return False

        wait_until(ready, 10)
        api("add", {"path": str(project), "depth": 0})
        projects = {p["domain"]: p["id"] for p in api("state")["projects"]}
        assert len(projects) == 2
        for project_id in projects.values():
            api("trust", {"id": project_id})
        origin = f"http://target.localhost:{port + 1}"
        for path in (
            "/docs?api-docs.json",
            "/openapi.json",
            "/v3/api-docs",
            "/swagger.json?chunked",
        ):
            status, headers, payload = proxy("GET", path)
            assert status == 200
            spec = json.loads(payload)
            assert spec["servers"][0]["url"].rstrip("/") == origin + "/base", spec
            assert (
                spec["paths"]["/echo"]["servers"][0]["url"].rstrip("/")
                == origin + "/path"
            )
            assert (
                spec["paths"]["/echo"]["post"]["servers"][0]["url"].rstrip("/")
                == origin + "/operation"
            )
            assert "ETag" not in headers and headers["Cache-Control"] == "no-store"
            assert "Transfer-Encoding" not in headers
            assert int(headers["Content-Length"]) == len(payload)
            event = api("state")["events"][0]
            assert event["response_bytes"] == len(payload) and event["complete"]
        _, headers, payload = proxy(
            "GET",
            "/openapi.json?revalidate",
            headers={
                "Host": f"preview.localhost:{port + 1}",
                "If-None-Match": '"old"',
                "Accept-Encoding": "gzip",
                "X-Forwarded-Host": "other.example",
                "X-Forwarded-Proto": "https",
            },
        )
        assert (
            headers["X-Seen-Encoding"] == "identity" and not headers["X-Seen-Validator"]
        )
        assert (
            json.loads(payload)["servers"][0]["url"]
            == f"http://preview.localhost:{port + 1}/base"
        )
        _, _, payload = proxy(
            "GET",
            "/custom/schema",
            headers={"Accept": "application/json, application/yaml"},
        )
        assert json.loads(payload)["servers"][0]["url"] == origin + "/base"
        _, _, payload = proxy("GET", "/swagger/v1/swagger.json")
        spec2 = json.loads(payload)
        assert spec2["host"] == f"target.localhost:{port + 1}"
        assert spec2["schemes"] == ["http"] and spec2["basePath"] == "/base"
        for path, expected in [
            ("/ordinary", b"ordinary bytes"),
            ("/ordinary.json", document),
            ("/openapi.json?fixed", document),
            ("/swagger.json?large", large),
            ("/openapi.json?invalid", b"{invalid"),
            ("/openapi.json?wrong", b'{"openapi":"3.0.3","message":"ordinary"}'),
        ]:
            status, headers, payload = proxy("GET", path)
            assert (
                status == 200
                and payload == expected
                and headers.get("ETag") == '"upstream"'
            ), path
        api("capture", {"enabled": True})
        server = urlsplit(spec["paths"]["/echo"]["post"]["servers"][0]["url"])
        request_body = json.dumps({"value": "hello"})
        status, _, payload = proxy(
            "POST",
            server.path.rstrip("/") + "/echo?name=hello",
            request_body,
            {"Content-Type": "application/json", "Host": server.netloc},
        )
        assert status == 201 and json.loads(payload) == {
            "path": "/operation/echo?name=hello",
            "body": {"value": "hello"},
        }
        event = api("state")["events"][0]
        assert (
            event["to"] == projects["target.localhost"]
            and event["path"] == "/operation/echo"
        )
        assert (
            event["method"] == "POST" and event["status"] == 201 and event["complete"]
        )
        assert event["request_bytes"] > 0 and event["response_bytes"] > 0
        details = api("traffic/" + str(event["id"]))
        assert ["name", "hello"] in details["query"]
        assert (
            "hello" in details["request_body"] and "hello" in details["response_body"]
        )
        direct = http.client.HTTPConnection("127.0.0.1", backend.server_port, timeout=5)
        direct.request("GET", "/openapi.json")
        assert direct.getresponse().read() == document
        direct.close()
        print("Swagger proxy integration passed")
    finally:
        process.terminate()
        process.wait(timeout=10)
        backend.shutdown()
        backend.server_close()
        thread.join()
