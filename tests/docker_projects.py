"""Check Dockerfile and dynamic Compose ports on an available local Docker engine."""

import concurrent.futures
import http.client
import os
import socket
import subprocess
import tempfile
from pathlib import Path

from desktop import api as command
from desktop import check_ports, wait_until


def docker(*args):
    return subprocess.check_output(["docker", *args], text=True, timeout=45).strip()


def api(action, body=None):
    return command(action, body, port=port)


def response(project):
    client = http.client.HTTPConnection("127.0.0.1", port + 1, timeout=3)
    try:
        client.request("GET", "/", headers={"Host": project["domain"]})
        r = client.getresponse()
        return r.status, r.read().strip()
    finally:
        client.close()


docker("image", "inspect", "busybox:latest", "--format", "{{.Id}}")
with tempfile.TemporaryDirectory(prefix="branchquay-http-") as temp:
    root = Path(temp)
    folder = root / "site"
    folder.mkdir()
    (folder / "Dockerfile").write_text("""FROM busybox:latest
RUN mkdir /site && echo web-ok > /site/index.html
EXPOSE 8080
CMD ["httpd", "-f", "-p", "8080", "-h", "/site"]
""")
    (folder / "compose.yaml").write_text("""services:
  web:
    image: busybox:latest
    stop_grace_period: 2s
    pull_policy: never
    ports: ["127.0.0.1::8080"]
    command: ["sh", "-c", "echo compose-ok > /tmp/index.html && httpd -f -p 8080 -h /tmp"]
""")
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        port = sock.getsockname()[1]
    check_ports(port)
    proc = subprocess.Popen(
        ["target/debug/branchquay", "serve", "--http", "--port", str(port)],
        env=dict(os.environ, BRANCHQUAY_HOME=str(root / "state")),
    )
    resource = None
    try:

        def ready():
            try:
                with socket.create_connection(("127.0.0.1", port), 0.2):
                    return True
            except OSError:
                return False

        wait_until(ready, 8)
        api("add", {"path": str(folder), "depth": 0})

        def site():
            return api("state")["projects"][0]

        key = {"id": site()["id"]}
        resource = f"branchquay-{key['id']}-{proc.pid}"
        assert site()["runtime"] == "compose"
        api("trust", key)
        assert api("start", key)["port"] > 0
        assert response(site()) == (200, b"compose-ok")
        with concurrent.futures.ThreadPoolExecutor(max_workers=1) as pool:
            stopping = pool.submit(api, "stop", key)
            wait_until(lambda: site().get("stopping") or stopping.done(), 5)
            assert site().get("stopping") and not stopping.done(), (
                "control API blocked while stopping"
            )
            stopping.result()
        api("runtime", dict(key, runtime="docker"))
        assert not site()["trusted"] and site()["port"] == 8080
        api("trust", key)
        assert response(site()) == (200, b"web-ok")
        assert docker("port", resource, "8080").startswith("127.0.0.1:")
        docker("stop", "-t", "1", resource)
        wait_until(lambda: not site()["running"], 18)
        assert site()["startup_error"]
        api("start", key)
        assert response(site()) == (200, b"web-ok")
        api("stop", key)
        print(
            "Dynamic Compose proxy, Dockerfile autostart, external exit and restart passed"
        )
    finally:
        proc.terminate()
        proc.wait(timeout=18)
        if resource:
            subprocess.run(
                ["docker", "compose", "-p", resource, "down"], cwd=folder, check=True
            )
            tag = "branchquay/site:" + key["id"]
            if docker("image", "ls", "-q", tag):
                docker("image", "rm", tag)
    check_ports(port)
