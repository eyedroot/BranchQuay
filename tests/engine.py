"""Exercise engine selection and runtime overrides against isolated local Docker stand-ins."""

import http.client
import json
import os
import socket
import subprocess
import sys
import tempfile
from contextlib import contextmanager
from pathlib import Path

from desktop import check_ports, wait_until

BINARY = Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/branchquay").resolve()


def request(op, body=None, *, fails=False):
    client = http.client.HTTPConnection("127.0.0.1", port, timeout=8)
    try:
        client.request(
            "GET" if body is None else "POST",
            "/api/" + op,
            json.dumps(body) if body is not None else None,
            {"X-BranchQuay": "1"},
        )
        r = client.getresponse()
        value = json.loads(r.read())
        assert r.status == (400 if fails else 200), (op, r.status, value.get("error"))
        return value
    finally:
        client.close()


@contextmanager
def server():
    check_ports(port)
    process = subprocess.Popen(
        [BINARY, "--port", str(port), "serve", "--http"], env=env
    )
    try:

        def available():
            assert process.poll() is None
            try:
                with socket.create_connection(("127.0.0.1", port), 0.1):
                    return True
            except OSError:
                return False

        wait_until(available, 10)
        yield
    finally:
        process.terminate()
        process.wait(timeout=10)


with tempfile.TemporaryDirectory(prefix="branchquay-engine-") as tmp:
    root = Path(tmp).resolve()
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    project = root / "store"
    project.mkdir()
    (project / "artisan").touch()
    (project / "Dockerfile").write_text(
        "FROM php:8.2-fpm AS base\nFROM base\nCOPY . /app\n"
    )
    (project / "compose.yaml").write_text("services: {}\n")
    (project / "config").mkdir()
    (project / "config/l5-swagger.php").write_text(
        "<?php\n'routes' => [\n 'api' => 'docs/ui',\n],\n"
    )
    (project / "resources").mkdir()
    (project / "public").mkdir()
    (project / "package.json").write_text(
        '{"devDependencies":{"laravel-mix":"*"},"scripts":{"dev":"mix"}}'
    )
    (project / "yarn.lock").touch()
    (project / "webpack.mix.js").touch()
    env = dict(
        os.environ,
        PATH=f"{root}:" + os.environ["PATH"],
        BRANCHQUAY_HOME=str(root / "profile"),
        ENGINE_TEST=str(root),
    )
    for key in ("DOCKER_HOST", "DOCKER_CONTEXT"):
        env.pop(key, None)
    docker = root / "docker"
    docker.write_text("""#!/bin/sh
echo "$DOCKER_HOST $*" >> "$ENGINE_TEST/calls"
case "$1 $2" in
    'context ls') printf 'local-a\\tunix:///tmp/a.sock\\ttrue\\nlocal-b\\tunix:///tmp/b.sock\\tfalse\\nremote\\tssh://tester\\tfalse\\n' ;;
    'ps '*|'info '*) exit 0 ;;
    *) exit 1 ;;
esac
""")
    docker.chmod(0o700)

    def listing():
        return request("services")

    def site():
        return next(
            p for p in request("state")["projects"] if p["path"] == str(project)
        )

    with server():
        request("add", {"path": str(project), "depth": 0})
        item = site()
        assert item["runtime"] == "docker-php", item["runtime"]
        assert item["runtime_image"] == "php:8.2-fpm"
        assert item["open_url"] == item["url"] + "/docs/ui"
        assert "asset_build" not in item
        request("runtime", {"id": item["id"], "runtime": "docker-php-mix"})
        assert site()["asset_build"] == "yarn run dev" and "open_url" not in site()
        request("runtime", {"id": item["id"], "runtime": None})

        key = {"id": item["id"]}
        request("trust", key)
        request("runtime", dict(key, runtime="process"))
        assert not site()["trusted"] and site()["command"][0] == "php"
        request("runtime", dict(key, runtime="arbitrary"), fails=True)
        assert site()["runtime"] == "process"
        assert listing()["engine"]["id"] == "local-a"
        assert "remote" not in [e["id"] for e in listing()["engine"]["options"]]
        request("engine/select", {"id": "remote"}, fails=True)
        request("engine/select", {"id": "local-b"})
        assert listing()["engine"]["id"] == "local-b"
        assert "unix:///tmp/b.sock ps " in (root / "calls").read_text()
    with server():
        assert site()["runtime_override"] == "process"
        assert listing()["engine"]["id"] == "local-b"
        request("runtime", dict(key, runtime=None))
        assert site()["runtime"] == "docker-php"
        request("trust", key)
        request("engine/select", {"id": "auto"})
        assert listing()["engine"]["id"] == "local-a" and not site()["trusted"]
        request("trust", key)
        (project / "Dockerfile").write_text("FROM php:8.3-fpm\n")
        request("scan", {})
        assert not site()["trusted"] and site()["runtime_image"] == "php:8.3-fpm"
        assert not any(
            "context use" in line for line in (root / "calls").read_text().splitlines()
        )
    print(
        "Runtime choice, trust, engine routing, persistence and Dockerfile changes passed"
    )

    with server():
        import concurrent.futures

        folder = root / "delay"
        folder.mkdir()
        (folder / "worker.py").write_text("""import os,time,socket
from pathlib import Path
with open('attempts','a') as f:
    f.write('start\\n')
while not Path('continue').is_file():
    time.sleep(.05)
listener=socket.socket()
listener.bind(('127.0.0.1',int(os.environ['PORT'])))
listener.listen()
time.sleep(60)
""")
        cmd = json.dumps([sys.executable, "worker.py"])
        (folder / "branchquay.toml").write_text(f"[services.web]\ncommand={cmd}\n")
        request("add", {"path": str(folder), "depth": 0})

        def delayed():
            return next(p for p in request("state")["projects"] if p["name"] == "web")

        project_id = {"id": delayed()["id"]}
        request("trust", project_id)
        with concurrent.futures.ThreadPoolExecutor(max_workers=2) as pool:
            a, b = [pool.submit(request, "start", project_id) for _ in range(2)]
            wait_until(lambda: (folder / "attempts").exists(), 4)
            try:
                assert delayed()["starting"] and not delayed()["running"]
                request("engine/select", {"id": "local-b"}, fails=True)
            finally:
                (folder / "continue").touch()
            assert a.result()["port"] == b.result()["port"]
        assert delayed()["running"] and not delayed()["starting"]
        assert (folder / "attempts").read_text().splitlines() == ["start"]
        request("stop", project_id)
        (folder / "worker.py").write_text(
            "print('EADDRINUSE')\nprint('password=hiddensample')\nraise SystemExit(1)\n"
        )
        assert "already in use" in request("start", project_id, fails=True)["error"]
        assert not delayed()["running"] and not delayed()["starting"]
        assert "already in use" in delayed()["startup_error"]
        log = request("logs/" + project_id["id"])["logs"]
        assert "EADDRINUSE" in log and "hiddensample" not in log
        print("Concurrent starts, readiness, exit reporting and log redaction passed")
        node = root / "mono"
        web = node / "apps" / "shop"
        (web / "node_modules").mkdir(parents=True)
        (node / "pnpm-workspace.yaml").write_text("packages:\n  - apps/*\n")
        (node / "package.json").write_text(
            '{"devEngines":{"runtime":{"name":"node","version":"22.12.0"}},"scripts":{"dev":"turbo run dev"}}'
        )
        (web / "package.json").write_text(
            '{"scripts":{"dev":"next dev -p 3000"},"dependencies":{"next":"*","ui-kit":"*"}}'
        )
        (web / "node_modules" / "ui-kit").symlink_to(
            node / "missing", target_is_directory=True
        )
        request("add", {"path": str(node), "depth": 2})
        (app,) = [
            p for p in request("state")["projects"] if p["path"].startswith(str(node))
        ]
        assert app["name"] == "shop" and "3000" not in app["command"]
        assert app["node_version"] == "22.12.0"

        key = {"id": app["id"]}
        request("trust", key)
        error = request("start", key, fails=True)["error"]
        assert "ui-kit" in error and "pnpm install" in error, error
        print(
            "Workspace root skipped, app assigned dynamic port, stale dependency detected"
        )

    failing_docker = """#!/bin/sh
echo "$DOCKER_HOST $*" >> "$ENGINE_TEST/calls"
case "$1" in
 context) printf 'local-a\\tunix:///tmp/a.sock\\ttrue\\n';;
 build)
    while [ "$1" != --iidfile ]; do shift || exit 4; done
    echo "sha256:abcd" > "$2" ;;
 run)
    if [ -e "$ENGINE_TEST/fail-before-create" ]; then exit 125; fi
    while [ "$#" -gt 0 ]; do
        if [ "$1" = --cidfile ]; then
            printf '%064d' 1 > "$2"
            break
        fi
        shift
    done
    touch "$ENGINE_TEST/created"
    if [ -e "$ENGINE_TEST/wait-for-cancel" ]; then exec sleep 20; fi
    echo 'container start refused' >&2
    exit 125 ;;
 rm) echo "$*" >> "$ENGINE_TEST/removed" ;;
 *) exit 1 ;;
esac
"""
    docker.write_text(failing_docker)
    docker.chmod(0o700)
    image = root / "container"
    image.mkdir()
    (image / "Dockerfile").write_text("FROM scratch\nEXPOSE 8080")
    with server():
        request("add", {"path": str(image), "depth": 0})
        key = {
            "id": next(
                p["id"] for p in request("state")["projects"] if p["path"] == str(image)
            )
        }
        request("trust", key)
        request("start", key, fails=True)
        assert "container start refused" in request("logs/" + key["id"])["logs"]
        removed = root / "removed"
        assert removed.read_text().splitlines() == ["rm -f " + "1".zfill(64)]
        (root / "fail-before-create").touch()
        request("start", key, fails=True)
        assert len(removed.read_text().splitlines()) == 1
        (root / "fail-before-create").unlink()
        (root / "created").unlink()
        (root / "wait-for-cancel").touch()
    with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
        with server():
            attempt = pool.submit(request, "start", key, fails=True)
            wait_until(lambda: (root / "created").exists(), 4)
        try:
            attempt.result()
        except (ConnectionError, http.client.RemoteDisconnected):
            pass
    assert removed.read_text().splitlines() == ["rm -f " + "1".zfill(64)] * 2
    print(
        "Docker run failure and shutdown reclaimed only the newly created container IDs"
    )

    env["COLIMA_HOME"] = str(root / "colima")
    fake_colima = root / "colima-bin"
    fake_colima.mkdir()
    env["PATH"] = str(fake_colima) + ":" + env["PATH"]
    program = fake_colima / "colima"
    program.write_text("""#!/bin/sh
echo "$*" >> "$ENGINE_TEST/colima-requests"
touch "$ENGINE_TEST/active"
""")
    program.chmod(0o700)
    docker.write_text("""#!/bin/sh
case "$1" in
    context) printf 'colima\\tunix://%s/default/docker.sock\\ttrue\\n' "$COLIMA_HOME" ;;
    info) test -e "$ENGINE_TEST/active" || exit 1; echo '2 4294967296' ;;
    version|ps) test -e "$ENGINE_TEST/active" ;;
    *) exit 1 ;;
esac
""")
    docker.chmod(0o700)
    with server():
        cli = [BINARY, "--port", str(port)]

        def engine_cli(*args):
            return json.loads(subprocess.check_output([*cli, "engine", *args], env=env))

        assert engine_cli()["connected"] is False
        engine_cli("use", "colima")
        selected = listing()["engine"]
        assert not selected["automatic"]
        if sys.platform == "darwin":
            ram = int(subprocess.check_output(["/usr/sbin/sysctl", "-n", "hw.memsize"]))
            gib_limit = 3 * ram // (4 * 2**30)
            cores = os.cpu_count()
            if gib_limit < 64:
                request("engine/start", {"cpu": 1, "memory": gib_limit + 1}, fails=True)
            if cores < 32:
                request("engine/start", {"cpu": cores + 1, "memory": 1}, fails=True)
            assert selected["presets"] == [
                {"cpu": cpu, "memory": mem}
                for cpu, mem in [(2, 4), (4, 8), (8, 16)]
                if cpu <= cores and mem <= gib_limit
            ]
            assert engine_cli()["presets"] == selected["presets"]
        request("engine/start", {"cpu": 2, "memory": 0}, fails=True)
        assert not (root / "colima-requests").exists()
        engine_cli("start", "2", "4")
        assert engine_cli()["limits"] == {"cpu": 2, "memory_bytes": 4294967296}
        request("engine/start", {"cpu": 4, "memory": 8}, fails=True)
        assert (root / "colima-requests").read_text().splitlines() == [
            "start --activate=false --cpu 2 --memory 4"
        ]
    print(
        "CLI selects a local engine and configures only a stopped Colima without global activation"
    )
