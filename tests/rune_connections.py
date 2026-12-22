"""Exercise local connection choices without modifying the test checkout."""

import json
import tempfile
from pathlib import Path

from desktop import check_ports, wait_until
from rune_live import Desktop, PORT, api


def current():
    site, = api("state")["projects"]
    return site


def select(app, key, value):
    app.tap(key)
    app.call("input", event={"type": "menu-pick", "id": value})


def exercise(home, root):
    (home / "desktop.json").write_text(json.dumps({"requests_height": 630}))
    app = Desktop(home)
    try:
        app.call("hello")
        api("add", {"path": str(root), "depth": 0})
        site = current()
        key = {"id": site["id"]}
        api("trust", key)
        app.tap("project-" + site["id"])
        app.expect("connections-fold")
        assert not app.has("DB_HOST")
        app.tap("connections-fold")
        app.expect("DB_HOST")
        select(app, "DB_HOST", "host")
        wait_until(lambda: current().get("connections", {}).get("DB_HOST") == "host", 5)
        assert not current()["trusted"]
        app.tap("local-https")
        wait_until(lambda: current().get("local_https"), 5)
        app.tap("project-action")
        app.expect("confirm-trust")
        assert "DB_HOST" in str(app.elements())
        app.tap("trust-only")
        wait_until(lambda: current()["trusted"], 5)
    finally:
        app.close()
    check_ports(PORT)
    app = Desktop(home)
    try:
        app.call("hello")
        assert current()["trusted"] and current()["local_https"]
        app.tap("project-" + site["id"])
        app.tap("connections-fold")
        app.expect("DB_HOST")
        nodes = {e.get("key"): e for e in app.elements()}
        assert "host.docker.internal" in nodes["DB_HOST"]["label"]
        assert nodes["local-https"]["role"] == "switch"
        app.tap("local-https")
        wait_until(lambda: not current().get("local_https"), 5)
        select(app, "DB_HOST", "original")
        wait_until(lambda: not current().get("connections"), 5)
        assert not current()["trusted"]
    finally:
        app.close()
    check_ports(PORT)


with tempfile.TemporaryDirectory() as work:
    folder = Path(work).resolve()
    home, root = folder / "home", folder / "web"
    home.mkdir()
    root.mkdir()
    (root / "artisan").touch()
    (root / "Dockerfile").write_text("FROM php:8.4-cli")
    env = root / ".env"
    env.write_text("DB_HOST=127.0.0.1\n")
    exercise(home, root)
    assert env.read_text() == "DB_HOST=127.0.0.1\n"
    print("Connection selection, review, persisted relaunch and reset passed")
