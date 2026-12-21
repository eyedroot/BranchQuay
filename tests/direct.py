import http.client
import json
import secrets
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time

binary = Path(__file__).resolve().parents[1] / "target/debug/branchquay"


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def wait_until(predicate, message, timeout=60):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = predicate()
        if result:
            return result
        time.sleep(0.25)
    raise AssertionError(message)


with tempfile.TemporaryDirectory(prefix="branchquay-direct-") as temp:
    root = Path(temp)
    app = root / "app"
    app.mkdir()
    password = secrets.token_hex(16)
    web_port = free_port()
    (app / "compose.yaml").write_text(f"""
services:
  db:
    image: postgres:17
    pull_policy: never
    environment:
      POSTGRES_USER: test
      POSTGRES_PASSWORD: "{password}"
      POSTGRES_DB: test
    networks: [isolated]
  client:
    image: postgres:17
    pull_policy: never
    environment:
      POSTGRES_PASSWORD: "{password}"
    command: ["sleep", "86400"]
    networks: [isolated]
  web:
    image: busybox:latest
    pull_policy: never
    command: ["sh", "-c", "echo hello > /tmp/index.html && httpd -f -p 8080 -h /tmp"]
    ports: ["127.0.0.1:{web_port}:8080"]
    networks: [isolated, frontend]
networks:
  frontend:
  isolated:
    internal: true
""")
    port = free_port()
    args = [binary, "--port", str(port)]
    env = dict(os.environ, BRANCHQUAY_HOME=str(root / "config"))
    process = subprocess.Popen(
        [*args, "serve", "--http"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL
    )
    stack = None

    def cli(*command):
        return json.loads(
            subprocess.check_output([*args, *command], env=env, stderr=subprocess.DEVNULL)
        )

    def api(method, path, body=None):
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
        payload = json.dumps(body) if body is not None else None
        conn.request(
            method, path, payload, {"X-BranchQuay": "1", "Content-Type": "application/json"}
        )
        response = conn.getresponse()
        result = json.loads(response.read())
        conn.close()
        assert response.status == 200, (path, response.status)
        return result

    def compose(*command, check=True):
        return subprocess.run(
            ["docker", "compose", "-p", stack, *command],
            cwd=app,
            capture_output=True,
            text=True,
            check=check,
        )

    def requests():
        db = compose(
            "exec",
            "-T",
            "client",
            "sh",
            "-c",
            'PGPASSWORD="$POSTGRES_PASSWORD" psql -h db -U test -d test -Atc "SELECT 1"',
            check=False,
        )
        web = compose(
            "exec",
            "-T",
            "client",
            "bash",
            "-c",
            r"""exec 3<>/dev/tcp/web/8080; printf 'GET / HTTP/1.0\r\nHost: web\r\n\r\n' >&3; grep -q hello <&3""",
            check=False,
        )
        return db.returncode == 0 and db.stdout.strip() == "1" and web.returncode == 0

    try:

        def ready():
            try:
                with socket.create_connection(("127.0.0.1", port), 0.2):
                    return True
            except OSError:
                return False

        wait_until(ready, "BranchQuay did not start")
        cli("add", str(app), "0")
        project = next(p for p in cli("state")["projects"] if p["runtime"] == "compose")
        stack = f"branchquay-{project['id']}-{process.pid}"
        cli("trust", project["id"])
        cli("start", project["id"])
        proxy = http.client.HTTPConnection("127.0.0.1", port + 1, timeout=5)
        try:
            proxy.request("GET", "/", headers={"Host": project["domain"]})
            response = proxy.getresponse()
            assert response.status == 200 and response.read().strip() == b"hello"
        finally:
            proxy.close()
        state = wait_until(
            lambda: (
                s
                if (s := api("GET", "/api/state")).get("tracking", {}).get("status") == "active"
                and s.get("containers")
                else None
            ),
            "Tracking did not become active",
        )
        assert len(state["containers"]) >= 3
        wait_until(requests, "PostgreSQL or web did not become ready")

        def direct_events():
            events = api("GET", "/api/state")["events"]
            traffic = {e["port"]: e for e in events if e.get("kind") == "tcp"}
            return traffic if {5432, 8080} <= traffic.keys() else None

        observed = wait_until(direct_events, "Expected both PostgreSQL and web connections", 15)
        print(
            [
                (e["source_name"], e["target_name"], e["port"], e["protocol"], e["state"])
                for e in observed.values()
            ],
            flush=True,
        )
        for dest, service in [(5432, "db"), (8080, "web")]:
            event = observed[dest]
            assert event["source_name"] == "client" and event["target_name"] == service
            assert event["from"] != event["to"]
            detail = api("GET", "/api/traffic/" + str(event["id"]))
            assert detail == event and password not in json.dumps(detail)
        assert observed[5432]["protocol"] == "PostgreSQL"
        time.sleep(2.5)
        assert {e["id"] for e in direct_events().values()} == {e["id"] for e in observed.values()}

        if os.environ.get("TEST_DIRECT_UI") == "1":
            for _ in range(2):
                assert requests()
            time.sleep(1.5)
            subprocess.run(["node", "tests/direct-view.cjs", str(port)], check=True, timeout=35)

        hold = max(0, int(os.environ.get("BRANCHQUAY_DIRECT_HOLD", "0")))
        deadline = time.monotonic() + hold
        while time.monotonic() < deadline:
            assert requests()
            time.sleep(1)

        events = api("GET", "/api/state")["events"]
        ids = [event["id"] for event in events]
        assert len(ids) == len(set(ids)), "Duplicate traffic identifiers"
        api("POST", "/api/clear", {})
        assert api("GET", "/api/state")["events"] == []
        cli("stop", project["id"])
        print("Direct PostgreSQL and HTTP traffic, detail, deduplication, clear and stop passed")
    finally:
        process.terminate()
        try:
            process.wait(timeout=15)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()
        if stack:
            compose("down", "--volumes", check=True)
