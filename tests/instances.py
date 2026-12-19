import http.client
import json
import os
import socket
import subprocess
import tempfile
import time
import uuid
from pathlib import Path

binary = Path(__file__).resolve().parents[1] / "target/debug/branchquay"


def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def wait_until(predicate, message, timeout=90):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = predicate()
        if result:
            return result
        time.sleep(0.3)
    raise AssertionError(message)


with tempfile.TemporaryDirectory(prefix="branchquay-instances-") as temp:
    env = dict(os.environ, BRANCHQUAY_HOME=str(Path(temp) / "config"))
    port = free_port()
    process = None
    created = []
    volumes = {}
    password_values = set()

    def start_server():
        global process
        process = subprocess.Popen(
            [binary, "--port", str(port), "serve", "--http"],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )

        def ready():
            if process.poll() is not None:
                raise AssertionError("BranchQuay exited")
            try:
                with socket.create_connection(("127.0.0.1", port), 0.2):
                    return True
            except OSError:
                return False

        wait_until(ready, "BranchQuay did not start")

    def stop_server():
        process.terminate()
        process.wait(timeout=20)

    def request(method, path, body=None, expected=200):
        conn = http.client.HTTPConnection("127.0.0.1", port, timeout=120)
        conn.request(
            method,
            path,
            json.dumps(body) if body is not None else None,
            {"X-BranchQuay": "1", "Content-Type": "application/json"},
        )
        response = conn.getresponse()
        result = json.loads(response.read())
        conn.close()
        if expected == 200:
            assert response.status == 200, (path, response.status, result.get("error"))
        else:
            assert response.status >= 400, (path, response.status)
        return result

    def action(name, body, expected=200):
        return request("POST", "/api/services/" + name, body, expected)

    def listing():
        value = request("GET", "/api/services")
        for password in password_values:
            assert password not in json.dumps(value), "Password appeared in service listing"
        return value

    def create(kind, version):
        name = "bqtest" + uuid.uuid4().hex[:10]
        action("create", {"kind": kind, "name": name, "version": version, "port": 0, "web_port": 0})
        instance = wait_until(
            lambda: next((item for item in listing()["instances"] if item["name"] == name), None),
            "Instance not listed",
        )
        created.append(instance["id"])
        volumes[instance["id"]] = instance["volume"]
        assert instance["kind"] == kind and instance["version"] == version
        assert instance["volume"]
        return instance

    def docker(*args):
        return subprocess.run(
            ["docker", *args], capture_output=True, text=True, check=True
        ).stdout.strip()

    def container(instance_id):
        return docker(
            "ps",
            "-a",
            "--filter",
            "label=io.branchquay.instance=" + instance_id,
            "--format",
            "{{.ID}}",
        )

    def current(instance_id):
        return next(item for item in listing()["instances"] if item["id"] == instance_id)

    def start(instance_id):
        action("start", {"id": instance_id})
        return wait_until(lambda: container(instance_id), "Container not created")

    def assert_loopback(cid):
        bindings = json.loads(
            docker("inspect", cid, "--format", "{{json .HostConfig.PortBindings}}")
        )
        published = [entry for group in (bindings or {}).values() for entry in (group or [])]
        assert published and all(entry["HostIp"] in ("127.0.0.1", "::1") for entry in published)

    try:
        start_server()
        initial = listing()
        assert isinstance(initial["docker"], bool) and initial["docker"]
        assert any(
            item["kind"] == "postgres" and "17" in item["versions"] for item in initial["catalog"]
        )
        action(
            "create",
            {"kind": "postgres", "name": "../invalid", "version": "17", "port": 0, "web_port": 0},
            expected=400,
        )
        postgres = create("postgres", "17")
        pid = postgres["id"]
        credentials = action("credentials", {"id": pid})
        password_values.add(credentials["password"])
        listing()
        action(
            "create",
            {
                "kind": "postgres",
                "name": postgres["name"],
                "version": "17",
                "port": 0,
                "web_port": 0,
            },
            expected=400,
        )
        with socket.socket() as occupied:
            occupied.bind(("127.0.0.1", 0))
            occupied.listen()
            action(
                "create",
                {
                    "kind": "postgres",
                    "name": "bqtest" + uuid.uuid4().hex[:10],
                    "version": "17",
                    "port": occupied.getsockname()[1],
                    "web_port": 0,
                },
                expected=400,
            )
        cid = start(pid)
        assert_loopback(cid)

        def sql(statement):
            return subprocess.run(
                [
                    "docker",
                    "exec",
                    "-e",
                    "PGPASSWORD",
                    cid,
                    "psql",
                    "-h",
                    "127.0.0.1",
                    "-U",
                    credentials["username"],
                    "-d",
                    credentials["database"],
                    "-Atc",
                    statement,
                ],
                capture_output=True,
                text=True,
                check=False,
                env=dict(os.environ, PGPASSWORD=credentials["password"]),
            )

        wait_until(lambda: sql("SELECT 1").returncode == 0, "PostgreSQL did not start")
        assert (
            sql("CREATE TABLE saved (value integer); INSERT INTO saved VALUES (42)").returncode == 0
        )
        action("stop", {"id": pid})
        cid = start(pid)
        wait_until(lambda: sql("SELECT 1").returncode == 0, "PostgreSQL did not restart")
        assert sql("SELECT value FROM saved").stdout.strip() == "42"
        stop_server()
        start_server()
        cid = start(pid)
        wait_until(
            lambda: sql("SELECT 1").returncode == 0, "PostgreSQL did not survive server restart"
        )
        assert sql("SELECT value FROM saved").stdout.strip() == "42"
        if os.environ.get("TEST_REDIS") == "1":
            redis = create("redis", "7-alpine")
            rid = redis["id"]
            rcid = start(rid)
            assert_loopback(rcid)
            redis_password = action("credentials", {"id": rid})["password"]
            password_values.add(redis_password)

            def redis_cmd(*command):
                return subprocess.run(
                    ["docker", "exec", "-e", "REDISCLI_AUTH", rcid, "redis-cli", *command],
                    check=False,
                    env=dict(os.environ, REDISCLI_AUTH=redis_password),
                    capture_output=True,
                    text=True,
                )

            wait_until(lambda: redis_cmd("PING").stdout.strip() == "PONG", "Redis did not start")
            assert redis_cmd("SET", "key", "value").stdout.strip() == "OK"
            assert redis_cmd("GET", "key").stdout.strip() == "value"
            if os.environ.get("TEST_SERVICE_TRAFFIC") == "1":
                wait_until(
                    lambda: any(
                        c["name"] == redis["name"] for c in request("GET", "/api/state")["containers"]
                    ),
                    "Redis not observed before restart",
                    30,
                )
            action("stop", {"id": rid})
            rcid = start(rid)
            wait_until(
                lambda: redis_cmd("GET", "key").stdout.strip() == "value",
                "Redis persistence failed",
            )
            if os.environ.get("TEST_SERVICE_TRAFFIC") == "1":
                client = Path(temp) / "web"
                client.mkdir()
                (client / "compose.yaml").write_text(f"""
services:
  client:
    image: busybox:latest
    init: true
    pull_policy: never
    command: ["httpd", "-f", "-p", "8080"]
    ports: ["127.0.0.1:{free_port()}:8080"]
    networks: [cache]
networks:
  cache:
    external: true
    name: {redis["network"]}
""")

                def cli(*cmd):
                    return json.loads(
                        subprocess.check_output([binary, "--port", str(port), *cmd], env=env)
                    )

                cli("add", str(client), "0")
                project = cli("state")["projects"][0]
                stack = f"branchquay-{project['id']}-{process.pid}"

                def compose(*commands):
                    return subprocess.run(
                        ["docker", "compose", "-p", stack, *commands],
                        cwd=client,
                        capture_output=True,
                        text=True,
                        check=True,
                    )

                try:
                    cli("trust", project["id"])
                    cli("start", project["id"])
                    wait_until(
                        lambda: len(cli("state")["containers"]) >= 3,
                        "Both services and Compose client must be observed",
                        30,
                    )
                    command = (
                        f'printf "PING\\r\\n" | nc -w 2 {redis["name"]} {redis["internal_port"]}'
                    )
                    def observe_redis_link():
                        request("POST", "/api/clear", {})
                        response = compose("exec", "-T", "client", "sh", "-c", command)
                        assert "NOAUTH" in response.stdout
                        wait_until(
                            lambda: any(
                                e.get("kind") == "tcp"
                                and e.get("source_name") == "client"
                                and e.get("target_name") == redis["name"]
                                and e.get("protocol") == "Redis"
                                for e in cli("state")["events"]
                            ),
                            "Direct Redis link missing",
                            6,
                        )

                    observe_redis_link()
                    action("stop", {"id": rid})
                    rcid = start(rid)
                    wait_until(
                        lambda: redis_cmd("PING").stdout.strip() == "PONG",
                        "Redis did not resume",
                    )
                    observe_redis_link()
                    print("Compose to standalone Redis before and after restart passed")
                finally:
                    cli("stop", project["id"])
                    compose("down")
            action("remove", {"id": rid})
        volume = current(pid)["volume"]
        action("stop", {"id": pid})
        action("remove", {"id": pid})
        assert all(item["id"] != pid for item in listing()["instances"])
        docker("volume", "inspect", volume)
        assert any(item["id"] == pid for item in listing()["archived"])
        action("restore", {"id": pid})
        cid = container(pid)
        wait_until(
            lambda: sql("SELECT value FROM saved").stdout.strip() == "42",
            "Restored volume lost its data",
        )
        action("remove", {"id": pid})
        print("Instance lifecycle, data retention, credentials and validation passed")
    finally:
        if process is not None and process.poll() is None:
            try:
                stop_server()
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()
        for instance_id in created:
            result = subprocess.run(
                ["docker", "ps", "-aq", "--filter", "label=io.branchquay.instance=" + instance_id],
                check=True,
                capture_output=True,
                text=True,
            )
            for cid in result.stdout.split():
                docker("stop", cid)
                docker("rm", cid)
            for net in docker(
                "network", "ls", "--filter", "label=io.branchquay.instance=" + instance_id, "-q"
            ).splitlines():
                docker("network", "rm", net)
        for volume in volumes.values():
            docker("volume", "rm", volume)
