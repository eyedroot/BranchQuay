"""Launch the macOS app with a disposable profile and exercise its shared server."""

import http.client
import json
import os
import plistlib
import socket
import ssl
import subprocess
import sys
import tempfile
import time
from pathlib import Path
from urllib.parse import urlsplit

APP = Path(
    sys.argv[1] if len(sys.argv) > 1 else "target/debug/BranchQuay.app"
).resolve()
PORT = int(os.environ.get("BRANCHQUAY_PORT", "47831"))


def api(action, request=None, *, port=PORT):
    client = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
    try:
        client.request(
            "GET" if request is None else "POST",
            "/api/" + action,
            None if request is None else json.dumps(request),
            {"X-BranchQuay": "1", "Content-Type": "application/json"},
        )
        response = client.getresponse()
        assert response.status == 200, (action, response.status)
        return json.loads(response.read())
    finally:
        client.close()


def wait_until(check, timeout):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if check():
            return
        time.sleep(0.1)
    raise TimeoutError("Desktop lifecycle transition timed out")


def check_ports(first=PORT):
    for port in [first, first + 1]:
        with socket.socket() as sock:
            sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            sock.bind(("127.0.0.1", port))
            sock.listen()


def site_address(project, admin_port):
    url = urlsplit(project["url"])
    assert url.scheme == "https" and url.hostname == project["domain"]
    assert url.port == admin_port + 1 or (admin_port == 47831 and url.port is None)
    return url


def start_managed_process(folder, request):
    folder.mkdir()
    (folder / "worker.py").write_text(
        """import os
import signal
import socket
import ssl
import time
from pathlib import Path
from urllib.parse import urlsplit

def finish(*_):
    time.sleep(0.2)
    Path("stopped").touch()
    raise SystemExit

signal.signal(signal.SIGTERM, finish)
listener = socket.socket()
listener.bind(("127.0.0.1", int(os.environ["PORT"])))
listener.listen()
Path("started").touch()
time.sleep(60)
"""
    )
    command = json.dumps([sys.executable, "worker.py"])
    (folder / "branchquay.toml").write_text(f"[services.worker]\ncommand={command}\n")
    request("add", {"path": str(folder), "depth": 0})
    project = next(p for p in request("state")["projects"] if p["path"] == str(folder))
    request("trust", {"id": project["id"]})
    request("start", {"id": project["id"]})
    wait_until((folder / "started").exists, 10)
    return folder / "stopped"


def check_mcp(config, project):
    calls = [
        ("initialize", {}),
        ("tools/list", {}),
        ("tools/call", {"name": "state", "arguments": {}}),
        ("tools/call", {"name": "start", "arguments": {"id": project["id"]}}),
    ]
    messages = [
        json.dumps({"jsonrpc": "2.0", "id": i, "method": method, "params": params})
        for i, (method, params) in enumerate(calls, 1)
    ]
    result = subprocess.run(
        [APP / "Contents/MacOS/BranchQuay", "mcp", "--port", str(PORT)],
        input="\n".join(messages) + "\n",
        env=dict(os.environ, BRANCHQUAY_HOME=str(config)),
        capture_output=True,
        check=True,
        text=True,
        timeout=15,
    )
    handshake, tools, state, denied = [
        json.loads(line)["result"] for line in result.stdout.splitlines()
    ]
    info = plistlib.loads((APP / "Contents/Info.plist").read_bytes())
    assert handshake["serverInfo"]["version"] == info["CFBundleShortVersionString"]
    assert {t["name"] for t in tools["tools"]} == {"state", "start", "stop"}
    listed = json.loads(state["content"][0]["text"])["projects"][0]
    assert listed["id"] == project["id"] and "command" not in listed
    assert denied["isError"] and not api("state")["projects"][0]["running"]


def exercise():
    check_ports()
    with tempfile.TemporaryDirectory() as work:
        config = Path(work) / "config"
        config.mkdir(mode=0o700)
        preferences = config / "desktop.json"
        window = {"position": [72, 64], "content_size": [966, 624], "scale": 1.0}
        preferences.write_text(json.dumps({"window": window}))
        root = Path(work).resolve() / "Sample"
        root.mkdir()
        (root / "index.html").write_text("BranchQuay")
        process = subprocess.Popen(
            [APP / "Contents/MacOS/BranchQuay"],
            env=dict(os.environ, BRANCHQUAY_HOME=str(config)),
        )

        def ready():
            assert process.poll() is None, "Desktop exited before startup"
            try:
                return (config / "ca.pem").exists() and api("state")["https"]
            except OSError:
                return False

        try:
            wait_until(ready, 30)
            assert not api("state")["roots"]
            assert len(api("services")["catalog"]) >= 10
            api("add", {"path": str(root), "depth": 0})
            (project,) = api("state")["projects"]
            assert not project["trusted"]
            check_mcp(config, project)
            api("trust", {"id": project["id"]})
            assert api("state")["projects"][0]["trusted"]
            url = site_address(project, PORT)
            site_port = url.port or 443
            context = ssl.create_default_context(cafile=str(config / "ca.pem"))
            context.verify_flags |= ssl.VERIFY_X509_STRICT
            client = http.client.HTTPSConnection(
                "localhost", site_port, timeout=10, context=context
            )
            try:
                client.request("GET", "/", headers={"Host": url.netloc})
                response = client.getresponse()
                assert response.status == 200 and response.read() == b"BranchQuay"
            finally:
                client.close()
            api("stop", {"id": project["id"]})
            api("capture", {"enabled": True})
            assert api("state")["capture"]
            api("remove", {"path": str(root)})
            assert not api("state")["projects"]
            stopped = start_managed_process(root.parent / "Worker", api)
        finally:
            if process.poll() is None:
                try:
                    subprocess.run(
                        [
                            "swift",
                            "-e",
                            "import AppKit\n"
                            "guard let app = NSRunningApplication(processIdentifier: "
                            + str(process.pid)
                            + '), app.bundleIdentifier == "io.github.eyedroot.branchquay", '
                            "app.terminate() else { exit(1) }",
                        ],
                        check=True,
                        timeout=30,
                    )
                    assert process.wait(timeout=30) == 0
                finally:
                    if process.poll() is None:
                        process.terminate()
                        process.wait(timeout=15)
        assert stopped.exists(), "The managed process did not receive SIGTERM"
        saved = json.loads(preferences.read_text())
        assert "sidebar_width" in saved, "Window layout was not saved on quit"
        bounds = saved["window"]
        points = [round(p / bounds["scale"]) for p in bounds["content_size"]]
        assert points == window["content_size"], (points, "Window size did not restore")
        for port in [PORT, site_port]:
            with socket.socket() as sock:
                assert sock.connect_ex(("127.0.0.1", port)) != 0
        print(
            "Desktop startup, restored window size, MCP trust checks, service catalog, project trust, capture, managed process shutdown and port release passed"
        )


if __name__ == "__main__":
    exercise()
