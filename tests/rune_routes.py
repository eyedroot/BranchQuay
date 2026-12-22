"""Check a live worktree switch from graph selection through the receiving site panel."""

import json
import os
import subprocess
import tempfile
from pathlib import Path
from urllib.parse import urlsplit

from rune_live import PORT, Desktop, api

from desktop import check_ports, wait_until


def select(app, target):
    app.tap("route-target")
    app.call("input", event={"type": "menu-pick", "id": target})


def site(site_id):
    return next(p for p in api("state")["projects"] if p["id"] == site_id)


def nodes(app):
    return {n["key"]: n for n in app.elements() if n.get("key")}


def snapshot(app, name, region):
    if dest := os.environ.get("PREVIEW"):
        view = nodes(app)
        rect = list(view[region]["rect"])
        if region == "project-inspector":
            _, top, _, height = view["worktree-routing"]["rect"]
            rect[3] = top + height + 12 - rect[1]
        app.call("snap", path=str(Path(dest) / (name + ".png")), rect=rect)


def visit(home, project):
    return subprocess.check_output(
        [
            "curl",
            "-q",
            "--max-time",
            "15",
            "--noproxy",
            "*",
            "--fail",
            "--silent",
            "--show-error",
            "--resolve",
            f"{project['domain']}:{PORT + 1}:127.0.0.1",
            "--cacert",
            home / "ca.pem",
            "-H",
            "Sec-Fetch-Mode: navigate",
            project["url"] + "/",
        ]
    ).decode()


def check_switch(home, root, sibling, other):
    app = Desktop(home)
    try:
        app.call("hello")
        for directory in (root, other):
            api("add", {"path": str(directory), "depth": 0})
        sites = {Path(p["path"]): p for p in api("state")["projects"]}
        owner = sites[root]
        original, target, billing = [sites[k]["id"] for k in (root, sibling, other)]
        for key in (original, billing):
            api("trust", {"id": key})
        api("start", {"id": billing})
        assert visit(home, owner) == "original"
        app.expect("node-" + original)
        app.expect("node-" + billing)
        tree = nodes(app)
        assert tree["node-" + original]["rect"][2:] == tree["node-" + billing]["rect"][2:]
        assert tree["destination-" + billing]["text"] == urlsplit(sites[other]["url"]).netloc
        snapshot(app, "graph", "flow-graph")
        app.tap("node-" + original)
        app.expect("route-target")
        select(app, target)
        app.expect("route-review")
        assert not site(target)["trusted"] and not site(target)["running"]
        app.tap("route-review")
        app.tap("trust-only")
        app.expect("route-apply")
        app.tap("route-cancel")
        assert not site(original).get("route_target_id") and site(original)["running"]
        select(app, target)
        app.expect("route-apply")
        snapshot(app, "switch", "project-inspector")
        app.tap("route-apply")
        wait_until(
            lambda: (
                site(original).get("route_target_id") == target and not site(original)["running"]
            ),
            20,
        )
        assert site(target)["running"] and site(billing)["running"]
        assert visit(home, owner) == "feature"
        app.expect("route-reset")
        wait_until(
            lambda: (
                nodes(app).get("destination-" + target, {}).get("text")
                == urlsplit(owner["url"]).netloc
            ),
            10,
        )
        tree = nodes(app)
        assert tree["route-domain"]["text"] == urlsplit(owner["url"]).netloc
        assert tree["destination-" + target]["text"] == urlsplit(owner["url"]).netloc
        assert tree["node-" + target]["rect"][2:] == tree["node-" + billing]["rect"][2:]
        snapshot(app, "switched", "project-inspector")
        snapshot(app, "routed-graph", "flow-graph")
    finally:
        app.close()
    check_ports(PORT)

    app = Desktop(home)
    try:
        app.call("hello")
        assert not site(target)["running"]
        assert visit(home, owner) == "feature"
        app.tap("node-" + target)
        app.tap("route-reset")
        app.tap("route-apply")
        wait_until(
            lambda: not site(original).get("route_target_id") and not site(target)["running"], 20
        )
        assert visit(home, owner) == "original"
    finally:
        app.close()
    check_ports(PORT)


with tempfile.TemporaryDirectory() as work:
    folder = Path(work).resolve()
    home, root, sibling, other = (
        folder / k for k in ("home", "studio-api", "preview", "studio-billing")
    )
    home.mkdir()
    (home / "desktop-language").write_text("ko")
    (home / "desktop.json").write_text(
        json.dumps({"requests_height": 490, "detail_width": 404, "theme": 1})
    )
    root.mkdir()
    other.mkdir()
    (other / "index.html").write_text("billing")
    (root / "index.html").write_text("original")
    (root / ".env").write_text("ORIGIN=original\n")

    def git(*args):
        subprocess.run(
            [
                "git",
                "-C",
                str(root),
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                *args,
            ],
            check=True,
        )

    git("init", "-q", "-b", "main")
    git("add", "index.html")
    git("commit", "-qm", "initial")
    git("worktree", "add", "-qb", "feature/workspace-admin-view", str(sibling))
    (sibling / "index.html").write_text("feature")
    (sibling / ".env").write_text("ORIGIN=preview\n")
    check_switch(home, root, sibling, other)
    assert (root / ".env").read_text() == "ORIGIN=original\n"
    assert (sibling / ".env").read_text() == "ORIGIN=preview\n"
    print(
        "Uniform site cards, worktree selection, trust review, cancel, switch, restart and restore passed"
    )
