"""Exercise switching an existing hostname between trusted Git worktrees."""

import http.client
import json
import os
import socket
import ssl
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from desktop import check_ports, wait_until

PORT = int(os.environ.get("BRANCHQUAY_TEST_PORT", "49361"))
BINARY = Path("target/debug/branchquay").resolve()


def git(directory, *args):
    subprocess.run(
        ["git", "-C", str(directory), *args],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )


def api(action, body=None, expected=200):
    conn = http.client.HTTPConnection("127.0.0.1", PORT, timeout=90)
    try:
        conn.request(
            "GET" if body is None else "POST",
            "/api/" + action,
            None if body is None else json.dumps(body),
            {"X-BranchQuay": "1", "Content-Type": "application/json"},
        )
        response = conn.getresponse()
        result = json.loads(response.read())
        assert response.status == expected, (action, response.status, result.get("error"))
        return result
    finally:
        conn.close()


def ready():
    try:
        return api("state")["https"]
    except OSError:
        return False


def projects():
    return api("state")["projects"]


def visit(domain, ca, status=200):
    context = ssl.create_default_context(cafile=str(ca))
    conn = http.client.HTTPSConnection(domain, PORT + 1, context=context, timeout=60)
    conn._create_connection = lambda addr, *args, **kw: socket.create_connection(
        ("127.0.0.1", addr[1]), *args, **kw
    )
    try:
        conn.request("POST", "/echo?version=1", "hello", {"Content-Type": "text/plain"})
        response = conn.getresponse()
        data = response.read().decode()
        assert response.status == status and not response.getheader("Location")
        return data
    finally:
        conn.close()


def start(home):
    check_ports(PORT)
    process = subprocess.Popen(
        [BINARY, "--port", str(PORT), "serve"],
        env=dict(os.environ, BRANCHQUAY_HOME=str(home)),
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    wait_until(ready, 15)
    return process


with tempfile.TemporaryDirectory() as work:
    base = Path(work).resolve()
    repo, feature, broken, foreign, profile = (
        base / name for name in ("repo", "feature", "broken", "foreign", "profile")
    )
    repo.mkdir()
    git(repo, "init", "-b", "main")
    git(repo, "config", "user.email", "test@example.invalid")
    git(repo, "config", "user.name", "Test")
    (repo / "branchquay.toml").write_text(
        '[services.web]\nruntime="process"\ncommand=["python3", "server.py", "{port}"]\n'
        '[services.other]\nruntime="process"\ncommand=["python3", "server.py", "{port}"]\n'
    )
    (repo / "server.py").write_text("""import http.server, pathlib, sys, time
while pathlib.Path("hold").exists():
 time.sleep(.03)
class Handler(http.server.BaseHTTPRequestHandler):
 def do_POST(self):
  body=self.rfile.read(int(self.headers['Content-Length'])).decode()
  result='|'.join((pathlib.Path('variant').read_text(),self.headers['Host'],self.path,body)).encode()
  self.send_response(200); self.send_header('Content-Length',str(len(result))); self.end_headers(); self.wfile.write(result)
 def log_message(self,*args): pass
http.server.ThreadingHTTPServer(('127.0.0.1',int(sys.argv[1])),Handler).serve_forever()
""")
    (repo / "variant").write_text("main")
    (repo / ".env").write_text("EXAMPLE=unchanged\n")
    git(repo, "add", "branchquay.toml", "server.py", "variant", ".env")
    git(repo, "commit", "-m", "fixture")
    git(repo, "worktree", "add", "-b", "feature", str(feature))
    (feature / "variant").write_text("feature")
    git(repo, "worktree", "add", "-b", "broken", str(broken))
    (broken / "server.py").write_text("raise SystemExit(1)\n")
    foreign.mkdir()
    git(foreign, "init", "-b", "main")
    (foreign / "branchquay.toml").write_text((repo / "branchquay.toml").read_text())
    (foreign / "server.py").write_text((repo / "server.py").read_text())
    (foreign / "variant").write_text("foreign")
    process = start(profile)
    try:
        api("add", {"path": str(repo), "depth": 0})
        api("add", {"path": str(foreign), "depth": 0})
        entries = projects()
        main = next(p for p in entries if p["path"] == str(repo) and p["name"] == "web")
        target = next(p for p in entries if p["path"] == str(feature) and p["name"] == "web")
        bad = next(p for p in entries if p["path"] == str(broken) and p["name"] == "web")
        other = next(p for p in entries if p["path"] == str(feature) and p["name"] == "other")
        outsider = next(p for p in entries if p["path"] == str(foreign) and p["name"] == "web")
        original, selected = main["id"], target["id"]
        api("trust", {"id": original})
        api("worktree-route", {"id": original, "target": selected, "previous": original}, 400)
        for project in (target, bad, other, outsider):
            api("trust", {"id": project["id"]})
        assert (
            visit(main["domain"], profile / "ca.pem")
            == f"main|{main['domain']}:{PORT + 1}|/echo?version=1|hello"
        )
        assert selected in next(p for p in projects() if p["id"] == original)["route_candidates"]
        for invalid in (other["id"], outsider["id"], "missing"):
            api("worktree-route", {"id": original, "target": invalid, "previous": original}, 400)
        api("worktree-route", {"id": original, "target": bad["id"], "previous": original}, 400)
        assert visit(main["domain"], profile / "ca.pem").startswith("main|")
        hold = feature / "hold"
        hold.touch()
        with ThreadPoolExecutor(max_workers=1) as pool:
            switch = pool.submit(
                api, "worktree-route", {"id": original, "target": selected, "previous": original}
            )
            try:
                wait_until(
                    lambda: any(p["id"] == selected and p["starting"] for p in projects()), 6
                )
                assert visit(main["domain"], profile / "ca.pem").startswith("main|")
            finally:
                hold.unlink()
            switch.result(timeout=15)
        state = {p["id"]: p for p in projects()}
        assert state[original]["route_target_id"] == selected
        assert state[selected]["route_source_id"] == original
        assert state[selected]["running"] and not state[original]["running"]
        assert (
            visit(main["domain"], profile / "ca.pem")
            == f"feature|{main['domain']}:{PORT + 1}|/echo?version=1|hello"
        )
        assert visit(target["domain"], profile / "ca.pem").startswith("feature|")
        api("worktree-route", {"id": selected, "target": bad["id"], "previous": selected}, 400)
        process.terminate()
        process.wait(timeout=35)
        check_ports(PORT)
        process = start(profile)
        state = {p["id"]: p for p in projects()}
        assert state[original]["route_target_id"] == selected
        assert state[selected]["trusted"] and not state[selected]["running"]
        assert visit(main["domain"], profile / "ca.pem").startswith("feature|")
        assert any(
            e["to"] == selected and e["request_host"].split(":")[0] == main["domain"]
            for e in api("state")["events"]
        )
        api("worktree-route", {"id": original, "target": None, "previous": original}, 400)
        assert visit(main["domain"], profile / "ca.pem").startswith("feature|")
        api("worktree-route", {"id": original, "target": None, "previous": selected})
        assert visit(main["domain"], profile / "ca.pem").startswith("main|")
        assert (
            (repo / ".env").read_text() == (feature / ".env").read_text() == "EXAMPLE=unchanged\n"
        )
        api("stop", {"id": original})
        api("worktree-route", {"id": original, "target": selected, "previous": original})
        assert not any(p["running"] for p in projects())
        api("revoke", {"id": selected})
        visit(main["domain"], profile / "ca.pem", 502)
        assert not any(p["running"] for p in projects())
        feature.rename(base / "removed")
        api("scan", {})
        assert next(p for p in projects() if p["id"] == original)["route_unavailable"]
        visit(main["domain"], profile / "ca.pem", 502)
        api("worktree-route", {"id": original, "target": None, "previous": selected})
        assert visit(main["domain"], profile / "ca.pem").startswith("main|")
        print(
            "Worktree routes, trust, startup rollback, restart, stale and unavailable targets and reset passed"
        )
    finally:
        process.terminate()
        process.wait(timeout=35)
        check_ports(PORT)
