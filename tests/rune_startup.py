"""Exercise startup and failure indicators while a real local process changes state."""

import json
import os
import sys
import tempfile
from pathlib import Path

from rune_live import PORT, Desktop, api

from desktop import check_ports, wait_until


def project(site_id):
    return next(p for p in api("state")["projects"] if p["id"] == site_id)


def keyed(app):
    return {e["key"]: e for e in app.elements() if e.get("key")}


def text(element):
    return " ".join(str(element.get(key, "")) for key in ("text", "label", "help"))


with tempfile.TemporaryDirectory() as work:
    root = Path(work).resolve()
    profile, source = root / "profile", root / "slow"
    profile.mkdir()
    source.mkdir()
    (profile / "desktop-language").write_text("ko")
    (profile / "desktop.json").write_text(json.dumps({"theme": 1, "requests_height": 400}))
    (source / "branchquay.toml").write_text(
        '[services.studio-catalog-api]\nruntime="process"\ncommand='
        + json.dumps([sys.executable, "server.py"])
        + "\n"
        '[services.broken]\nruntime="process"\ncommand='
        + json.dumps([sys.executable, "broken.py"])
        + "\n"
    )
    (source / "server.py").write_text("""import http.server, os, pathlib, time
while not pathlib.Path("ready").exists(): time.sleep(.05)
http.server.ThreadingHTTPServer(("127.0.0.1", int(os.environ["PORT"])), http.server.SimpleHTTPRequestHandler).serve_forever()
""")
    (source / "broken.py").write_text("raise SystemExit(1)\n")
    app = Desktop(profile)
    try:
        app.call("hello")
        api("add", {"path": str(source), "depth": 0})
        sites = {p["name"]: p for p in api("state")["projects"]}
        slow, broken = sites["studio-catalog-api"]["id"], sites["broken"]["id"]
        for site_id in (slow, broken):
            api("trust", {"id": site_id})
        app.tap("project-" + slow)
        app.tap("project-action")
        wait_until(lambda: project(slow)["starting"], 10)
        app.expect("node-" + slow)
        app.expect("node-status-" + slow)
        assert "시작 중" in text(keyed(app)["node-status-" + slow])
        assert "시작 중" in text(keyed(app)["project-" + slow])
        tree = keyed(app)
        for key in ("project-status-" + slow, "project-status", "starting-sites"):
            assert "시작 중" in text(tree[key]), key
        assert "studio-catalog-api" in text(tree["starting-sites"])
        assert not api("state")["events"]
        if dest := os.environ.get("PREVIEW"):
            app.call("snap", path=str(Path(dest) / "startup.png"), rect=tree["window"]["rect"])
        app.tap("project-" + broken)
        assert app.has("node-status-" + slow) and app.has("starting-sites")
        (source / "ready").touch()
        wait_until(lambda: project(slow)["running"] and not project(slow)["starting"], 15)
        wait_until(lambda: not app.has("node-status-" + slow), 10)
        assert not app.has("starting-sites")
        app.tap("project-action")
        wait_until(lambda: bool(project(broken).get("startup_error")), 15)
        app.expect("node-" + broken)
        app.expect("node-status-" + broken)
        assert "시작 실패" in text(keyed(app)["node-status-" + broken])
        assert "시작 실패" in text(keyed(app)["project-" + broken])
        print("Starting, ready and failed states are visible before traffic and across selections")
    finally:
        app.close()
    check_ports(PORT)
