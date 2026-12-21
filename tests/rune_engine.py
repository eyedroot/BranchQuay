"""Exercise the runtime and Docker menus without changing a real Docker context."""

import os
import tempfile
from pathlib import Path

from rune_live import PORT, Desktop, api

from desktop import check_ports, wait_until


def pick(app, select, item):
    app.tap(select)
    app.call("input", event={"type": "menu-pick", "id": item})


with tempfile.TemporaryDirectory() as temp:
    root = Path(temp).resolve()
    home = root / "profile"
    home.mkdir()
    commands = root / "tools"
    commands.mkdir()
    docker = commands / "docker"
    docker.write_text("""#!/bin/sh
case "$1" in
    context) printf 'one\\tunix:///tmp/one.sock\\ttrue\\ntwo\\tunix:///tmp/two.sock\\tfalse\\n' ;;
    ps) exit 0 ;;
    info) sleep 0.35; echo "2 4294967296" ;;
    *) exit 1 ;;
esac
""")
    docker.chmod(0o700)
    os.environ["PATH"] = str(commands) + ":" + os.environ["PATH"]
    for key in ("DOCKER_CONTEXT", "DOCKER_HOST"):
        os.environ.pop(key, None)
    folder = root / "demo"
    folder.mkdir()
    (folder / "artisan").touch()
    (folder / "Dockerfile").write_text("FROM php:8.2-fpm")
    app = Desktop(home)
    try:
        app.call("hello")
        api("add", {"path": str(folder), "depth": 0})

        def current():
            return api("state")["projects"][0]

        site = current()
        app.tap("project-" + site["id"])
        app.expect("site-runtime")
        pick(app, "site-runtime", "process")
        wait_until(lambda: current()["runtime"] == "process", 5)
        app.tap("project-action")
        app.tap("trust-only")
        wait_until(lambda: current()["trusted"], 5)
        pick(app, "site-runtime", "auto")
        wait_until(
            lambda: current()["runtime"] == "docker-php" and not current()["trusted"], 5
        )
        app.tap("nav-settings")
        app.tap("settings-services")
        app.expect("engine-select")
        pick(app, "engine-select", "two")
        wait_until(lambda: current()["engine_name"] == "two", 5)
        wait_until(
            lambda: any("two" in (e.get("text") or "") for e in app.elements()), 6
        )
        pick(app, "engine-select", "auto")
        wait_until(lambda: current()["engine_name"] == "one", 5)
        app.tap("close-settings")
        app.tap("project-action")
        app.expect("confirm-trust")
        assert any(e.get("text") == "php:8.2-fpm" for e in app.elements())
        app.tap("confirm-trust")
        wait_until(lambda: current().get("startup_error"), 6)
        wait_until(
            lambda: any("artisan" in (e.get("text") or "") for e in app.elements()), 6
        )
        assert not current()["running"]
        print(
            "Rune runtime change, trust reset, Docker engine selection and failed launch passed"
        )
    finally:
        app.close()
    check_ports(PORT)
