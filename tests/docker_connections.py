"""Exercise container HTTPS, source attribution and environment overrides using disposable sites."""

import http.client
import json
import os
import subprocess
import tempfile
from pathlib import Path

from desktop import check_ports, wait_until

port = int(os.environ.get("BRANCHQUAY_TEST_PORT", "48951"))
binary = Path("target/debug/branchquay").resolve()


def docker(*args):
    return subprocess.check_output(["docker", *args], text=True, timeout=30).strip()


def api(action, body=None, expected=200):
    c = http.client.HTTPConnection("127.0.0.1", port, timeout=90)
    try:
        c.request(
            "GET" if body is None else "POST",
            "/api/" + action,
            None if body is None else json.dumps(body),
            {"X-BranchQuay": "1", "Content-Type": "application/json"},
        )
        r = c.getresponse()
        result = json.loads(r.read())
        assert r.status == expected, (action, r.status, result.get("error"))
        return result
    finally:
        c.close()


def exercise(root, pid):
    source, target = root / "source", root / "destination"
    (source / "public").mkdir(parents=True)
    (source / "vendor").mkdir()
    (source / "public/index.php").write_text("OK")
    (source / "vendor/autoload.php").touch()
    (source / "artisan").write_text('<?php passthru("php -S 0.0.0.0:8000 -t public");')
    (source / "Dockerfile").write_text("FROM php:8.4-cli\n")
    (source / ".env").write_text("DB_HOST=127.0.0.1\n")
    target.mkdir()
    (target / "index.html").write_text("target-ok")
    alternate = root.parent / "alternate"

    def git(*args):
        subprocess.run(
            [
                "git",
                "-C",
                str(target),
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                *args,
            ],
            check=True,
        )

    git("init", "-qb", "main")
    git("add", "index.html")
    git("commit", "-qm", "fixture")
    git("worktree", "add", "-qb", "feature", str(alternate))
    (alternate / "index.html").write_text("feature-ok")
    api("add", {"path": str(root), "depth": 1})
    sites = {p["name"]: p for p in api("state")["projects"]}
    src, dst = sites["source"], sites["destination"]
    assert src["runtime"] == "docker-php"
    key = {"id": src["id"]}
    api("trust", key)
    api("connection", dict(key, key="DB_HOST", target="host"))
    api("local-https", dict(key, enabled=True))
    assert not next(p for p in api("state")["projects"] if p["id"] == src["id"])["trusted"]
    api("trust", key)
    try:
        api("start", key)
    except AssertionError:
        print(api("logs/" + src["id"])["logs"][-750:])
        raise
    name = f"branchquay-{src['id']}-{pid}"
    api("connection", dict(key, key="DB_HOST", target=None), 400)
    assert docker("exec", name, "printenv", "DB_HOST") == "host.docker.internal"
    assert (source / ".env").read_text() == "DB_HOST=127.0.0.1\n"
    assert "PRIVATE KEY" not in docker("exec", name, "cat", "/branchquay-trust/ca.pem")

    def request(url, host=None):
        script = """
        $c=curl_init($argv[1]);
        $headers=['X-BranchQuay-Source: '.$argv[2]];
        if(isset($argv[3]))$headers[]='Host: '.$argv[3];
        curl_setopt_array($c,[CURLOPT_HTTPHEADER=>$headers,CURLOPT_RETURNTRANSFER=>1,CURLOPT_TIMEOUT=>12]);
        $body=curl_exec($c);
        echo json_encode([curl_getinfo($c,CURLINFO_RESPONSE_CODE),$body,curl_error($c)]);
        """
        return json.loads(
            docker("exec", name, "php", "-r", script, url, dst["id"], *([host] if host else []))
        )

    denied = request(dst["url"])
    assert denied[0] == 502, denied
    assert not next(p for p in api("state")["projects"] if p["id"] == dst["id"])["running"]
    api("trust", {"id": dst["id"]})
    for url in (dst["url"], "https://" + dst["domain"]):
        result = request(url)
        assert result == [200, "target-ok", ""], result
        event = api("state")["events"][0]
        assert (event["from"], event["to"]) == (src["id"], dst["id"]), event
        assert event["request_host"] == url.split("//")[1]
    use = sites["alternate"]["id"]
    api("trust", {"id": use})
    api("worktree-route", {"id": dst["id"], "previous": dst["id"], "target": use})
    assert request("https://" + dst["domain"]) == [200, "feature-ok", ""]
    event = api("state")["events"][0]
    assert (event["from"], event["to"], event["request_host"]) == (src["id"], use, dst["domain"])
    api("worktree-route", {"id": dst["id"], "previous": use, "target": None})
    assert request(dst["url"]) == [200, "target-ok", ""]
    assert request(dst["url"], src["domain"])[0] == 502
    event = api("state")["events"][0]
    assert (
        event.get("proxy_error") == "tls_name_mismatch" and event["request_host"] == src["domain"]
    )
    assert request("https://unregistered.localhost/")[0] == 0
    wait_until(
        lambda: any(
            e.get("proxy_error") == "tls_handshake" and e["from"] == src["id"]
            for e in api("state")["events"]
        ),
        4,
    )
    api("stop", key)
    wait_until(
        lambda: not docker("ps", "-q", "--filter", "label=io.branchquay.gateway=" + src["id"]), 8
    )
    api("stop", {"id": dst["id"]})
    print(
        "Docker HTTPS relay, CA validation, source, denied/mismatched hosts, auto-start, override and cleanup passed"
    )


if __name__ == "__main__":
    check_ports(port)
    with tempfile.TemporaryDirectory(dir=Path.home()) as work:
        home = Path(work).resolve() / "profile"
        proc = subprocess.Popen(
            [binary, "--port", str(port), "serve"], env=dict(os.environ, BRANCHQUAY_HOME=str(home))
        )
        try:
            wait_until(lambda: (home / "ca.pem").exists(), 10)
            exercise(home.parent / "apps", proc.pid)
        finally:
            proc.terminate()
            proc.wait(timeout=25)
        check_ports(port)
