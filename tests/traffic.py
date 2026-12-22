import http.client
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

binary = Path(__file__).resolve().parents[1] / "target/debug/branchquay"
secret = "traffic-test-sensitive-value"

class Echo(BaseHTTPRequestHandler):
    def do_POST(self):
        body = self.rfile.read(int(self.headers["Content-Length"]))
        result = json.dumps({"path": self.path, "body": json.loads(body)}).encode()
        self.send_response(201)
        self.send_header("Content-Type", "application/json")
        self.send_header("Set-Cookie", "session=" + secret)
        self.send_header("Content-Length", str(len(result)))
        self.end_headers()
        self.wfile.write(result)

    def log_message(self, *args):
        pass

def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]

backend = ThreadingHTTPServer(("127.0.0.1", 0), Echo)
thread = threading.Thread(target=backend.serve_forever, daemon=True)
thread.start()
with tempfile.TemporaryDirectory() as temp:
    root = Path(temp)
    app = root / "project"
    app.mkdir()
    (app / "branchquay.toml").write_text(
        '[services.source]\nruntime="external"\ndomain="source.localhost"\n'
        '[services.target]\nruntime="external"\ndomain="target.localhost"\n'
        f'port={backend.server_port}\n'
    )
    port = free_port()
    args = [binary, "--port", str(port)]
    env = dict(os.environ, BRANCHQUAY_HOME=str(root / "config"))
    process = subprocess.Popen([*args, "serve", "--http"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    def cli(*args_):
        return json.loads(subprocess.check_output([*args, *args_], env=env, stderr=subprocess.DEVNULL))

    def api(method, path, body=None):
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
        payload = json.dumps(body) if body is not None else None
        headers = {"X-BranchQuay": "1", "Content-Type": "application/json"}
        conn.request(method, path, payload, headers)
        response = conn.getresponse()
        value = json.loads(response.read())
        conn.close()
        assert response.status == 200, (path, response.status)
        return value

    def send():
        conn = http.client.HTTPConnection("127.0.0.1", port + 1, timeout=10)
        body = json.dumps({"safe": "hello", "password": secret, "token": secret})
        conn.request("POST", "/echo?name=hello&token=" + secret, body, {
            "Host": f"target.localhost:{port + 1}",
            "Origin": f"http://source.localhost:{port + 1}",
            "Content-Type": "application/json",
            "Cookie": "session=" + secret,
            "Authorization": "Bearer " + secret,
        })
        response = conn.getresponse()
        value = json.loads(response.read())
        assert response.status == 201
        assert value["path"] == "/echo?name=hello&token=" + secret
        assert value["body"]["password"] == secret
        conn.close()

    def state():
        return api("GET", "/api/state")

    try:
        for _ in range(100):
            if process.poll() is not None:
                raise RuntimeError("server exited")
            try:
                with socket.create_connection(("127.0.0.1", port), 0.1):
                    break
            except OSError:
                time.sleep(0.05)
        cli("add", str(app), "0")
        projects = {p["name"]: p for p in state()["projects"]}
        cli("trust", projects["target"]["id"])
        send()
        def failed(host):
            conn = http.client.HTTPConnection("127.0.0.1", port + 1, timeout=10)
            conn.request("GET", "/missing", headers={"Host": host})
            response = conn.getresponse()
            response.read()
            conn.close()
            assert response.status == 502

        failed(f"source.localhost:{port + 1}")
        error = state()["events"][0]
        assert error["to"] == projects["source"]["id"]
        assert error["proxy_error"] == "start_failed" and error["complete"]
        for domain in ("missing-a.localhost", "missing-b.localhost"):
            failed(f"{domain}:{port + 1}")
            error = state()["events"][0]
            assert error["request_host"] == f"{domain}:{port + 1}"
            assert error["to"] == f"unrouted:{domain}:{port + 1}"
            assert error["proxy_error"] == "unknown_site" and error["complete"]
            detail = api("GET", "/api/traffic/" + str(error["id"]))
            assert detail["request_body"] is None and detail["request_host"] == error["request_host"]
        before = len(state()["events"])
        for invalid in ("bad@example.test", "invalid.localhost:abc", "invalid.localhost:22:44"):
            failed(invalid)
            assert len(state()["events"]) == before
        send()
        print("Baseline proxy forwarded POST body, query and response")
        event = state()["events"][0]
        assert event["request_host"] == f"target.localhost:{port + 1}"
        assert event["request_scheme"] == "http"
        assert event["method"] == "POST"
        assert event["path"] == "/echo"
        assert event["from"] == projects["source"]["id"]
        assert event["to"] == projects["target"]["id"]
        assert event["status"] == 201 and event["complete"]
        assert event["request_bytes"] > 0 and event["response_bytes"] > 0
        assert event["at"] and event["duration_ms"] >= 0
        assert secret not in json.dumps(event)
        details = api("GET", "/api/traffic/" + str(event["id"]))
        assert details["request_body"] is None and details["response_body"] is None
        assert secret not in json.dumps(details)
        api("POST", "/api/capture", {"enabled": True})
        send()
        events = state()["events"]
        assert events[0]["id"] != event["id"] and events[1]["id"] == event["id"]
        details = api("GET", "/api/traffic/" + str(events[0]["id"]))
        assert details["method"] == "POST" and details["status"] == 201
        assert details["request_bytes"] > 0 and details["response_bytes"] > 0
        assert details["request_headers"] is not None and details["response_headers"] is not None
        assert any(pair[0] == "name" and pair[1] == "hello" for pair in details["query"])
        assert "hello" in details["request_body"] and "hello" in details["response_body"]
        assert secret not in json.dumps(details)
        api("POST", "/api/capture", {"enabled": False})
        for _ in range(81):
            send()
        latest = state()["events"]
        assert len(latest) == 80
        assert latest[-1]["id"] > events[0]["id"]
        assert api("GET","/api/traffic/"+str(latest[0]["id"]))["request_body"] is None
        api("POST", "/api/clear", {})
        assert state()["events"] == []
        print("Traffic metadata, redaction, capture and clear passed")
    finally:
        process.terminate()
        process.wait(timeout=10)
        backend.shutdown()
        backend.server_close()
        thread.join()
