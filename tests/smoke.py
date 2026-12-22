import json
import os
import socket
import ssl
import subprocess
import sys
import tempfile
import time
from pathlib import Path

binary = Path(__file__).resolve().parents[1] / "target/debug/branchquay"
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    app = root / "demo"
    app.mkdir()
    config = app / "branchquay.toml"
    config.write_text("""[services.web]
command = ["python3","-m","http.server","{port}","--bind","127.0.0.1"]
depends_on = ["data"]
[services.data]
runtime = "external"
""")
    (app / "index.html").write_text("Hello from BranchQuay")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    args = [binary, "--port", str(port)]
    env = dict(os.environ, BRANCHQUAY_HOME=str(root / "home"))
    def cli(*cmd):
        return json.loads(subprocess.check_output([*args, *cmd], env=env))
    def curl(*params):
        return subprocess.check_output(["curl","-q","-sS","--noproxy","*","--max-time","8",*params]).decode()
    server = subprocess.Popen([*args, "serve"], env=env)
    try:
        for _ in range(100):
            if server.poll() is not None:
                raise RuntimeError("server exited")
            try:
                socket.create_connection(("127.0.0.1",port),0.2).close()
                break
            except OSError:
                time.sleep(0.05)
        url = f"http://127.0.0.1:{port}"
        assert "BranchQuay" in curl(url)
        assert "error" in curl("-H","Origin: https://example.org",url+"/api/state")
        assert "error" in curl("-X","POST",url+"/api/scan")
        assert cli("state")["projects"] == []
        def certificate():
            context = ssl.create_default_context(cafile=str(root / "home/ca.pem"))
            with socket.create_connection(("127.0.0.1", port + 1), 3) as sock:
                with context.wrap_socket(sock, server_hostname="localhost") as stream:
                    return stream.getpeercert(binary_form=True)
        initial = certificate()
        cli("scan")
        assert certificate() == initial
        cli("add",app,"1")
        refreshed = certificate()
        assert refreshed != initial
        projects = {p["name"]:p for p in cli("state")["projects"]}
        web = projects["web"]
        if sys.platform == "darwin":
            leaf = root / "server.der"
            leaf.write_bytes(refreshed)
            subprocess.run([
                "/usr/bin/security", "verify-cert", "-L", "-N", "-p", "ssl",
                "-n", web["domain"], "-c", leaf, "-r", root / "home/ca.pem",
            ], check=True, stdout=subprocess.DEVNULL)
        data = projects["data"]["id"]
        def visit():
            return curl("--cacert",root/"home/ca.pem","--resolve",f"{web['domain']}:{port+1}:127.0.0.1",web["url"])
        assert "unavailable" in visit()
        context = ssl.create_default_context(cafile=str(root / "home/ca.pem"))
        try:
            with socket.create_connection(("127.0.0.1", port + 1), 3) as raw:
                with context.wrap_socket(raw, server_hostname="missing.localhost"):
                    raise AssertionError("Unknown hostname unexpectedly trusted")
        except ssl.SSLCertVerificationError:
            pass
        for _ in range(50):
            tls_events = [e for e in cli("state")["events"] if e.get("kind") == "tls"]
            if tls_events:
                break
            time.sleep(.05)
        assert len(tls_events) == 1
        event = tls_events[0]
        assert event["request_host"] == f"missing.localhost:{port + 1}"
        assert event["proxy_error"] == "tls_handshake" and event["complete"]
        assert event.get("status") is None and event.get("path") is None
        assert not any(p["running"] for p in cli("state")["projects"])
        untrusted = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
        try:
            with socket.create_connection(("127.0.0.1", port + 1), 3) as raw:
                with untrusted.wrap_socket(raw, server_hostname=web["domain"]):
                    raise AssertionError("Untrusted CA unexpectedly accepted")
        except ssl.SSLCertVerificationError:
            pass
        for _ in range(50):
            tls_events = [e for e in cli("state")["events"] if e.get("kind") == "tls"]
            if len(tls_events) == 2:
                break
            time.sleep(.05)
        assert len(tls_events) == 2
        assert tls_events[0]["to"] == web["id"]
        assert tls_events[0]["request_host"] == f"{web['domain']}:{port + 1}"
        assert not any(p["running"] for p in cli("state")["projects"])
        cli("trust",web["id"])
        assert "unavailable" in visit()
        cli("trust",data)
        assert visit() == "Hello from BranchQuay"
        assert all(p["running"] for p in cli("state")["projects"])
        assert cli("state")["events"][0]["status"] == 200
        request = {"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"state","arguments":{}}}
        response = subprocess.check_output([*args,"mcp"], input=json.dumps(request).encode(),env=env)
        assert "projects" in json.loads(response)["result"]["content"][0]["text"]
        cli("stop",web["id"])
        cli("stop",data)
        assert not any(p["running"] for p in cli("state")["projects"])
        config.write_text(config.read_text().replace("python3","python"))
        cli("scan")
        assert not next(p for p in cli("state")["projects"] if p["name"]=="web")["trusted"]
        cli("remove",app)
        assert not cli("state")["projects"]
        print("CLI, HTTP, TLS, dependency trust, on-demand start, MCP, stop and rescan passed")
    finally:
        server.terminate()
        server.wait(timeout=10)
