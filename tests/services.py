import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time

binary = Path(__file__).resolve().parents[1] / "target/debug/branchquay"

def free_port():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1",0))
        return sock.getsockname()[1]

with tempfile.TemporaryDirectory() as temp:
    root = Path(temp)
    demo = root / "app"
    demo.mkdir()
    (demo / "supabase").mkdir()
    (demo / "supabase/config.toml").write_text("[api]\nport = 54321\n")
    fake = root / "supabase"
    fake.write_text("""#!/bin/sh
echo "$*" >> calls
case "$1" in
 status) test -e ready || exit 1
         echo '{"API_URL":"http://127.0.0.1:54391","SERVICE_ROLE_KEY":"hidden-value"}' ;;
 start) touch ready ;;
 stop) mv ready stopped ;;
 *) exit 1 ;;
esac
""")
    fake.chmod(0o700)
    port = free_port()
    args = [binary,"--port",str(port)]
    env = dict(os.environ,BRANCHQUAY_HOME=str(root/"config"),PATH=str(root)+":"+os.environ["PATH"])
    server = subprocess.Popen([*args,"serve","--http"],env=env)
    def cli(*cmd):
        value = subprocess.check_output([*args,*cmd],env=env)
        assert b"hidden-value" not in value
        return json.loads(value)
    try:
        for _ in range(100):
            try:
                socket.create_connection(("127.0.0.1",port),0.2).close()
                break
            except OSError:
                time.sleep(0.05)
        cli("add",demo,"0")
        project = cli("state")["projects"][0]["id"]
        cli("trust",project)
        assert cli("start",project)["port"] == 54391
        cli("stop",project)
        assert (demo/"stopped").exists()
        (demo/"ready").touch()
        cli("start",project)
        cli("stop",project)
        assert (demo/"ready").exists()
        assert (demo/"calls").read_text().splitlines()==["status -o json","start","status -o json","stop","status -o json"]
        print("Supabase CLI contract and ownership passed with test double")
        if os.environ.get("TEST_COMPOSE")=="1":
            site = root / "web"
            site.mkdir()
            published = free_port()
            (site/"compose.yaml").write_text(f"""services:
  web:
    image: busybox:latest
    pull_policy: never
    ports: ["127.0.0.1:{published}:8080"]
    command: ["sh","-c","echo branchquay > /tmp/index.html && httpd -f -p 8080 -h /tmp"]
""")
            cli("add",site,"0")
            web = next(p for p in cli("state")["projects"] if p["runtime"]=="compose")
            cli("trust",web["id"])
            stack = f"branchquay-{web['id']}-{server.pid}"
            try:
                assert cli("start",web["id"])["port"] == published
                result=subprocess.check_output(["curl","-q","--noproxy","*","--retry","3","--retry-all-errors","-fsS",web["url"]])
                assert result.strip()==b"branchquay"
                cli("stop",web["id"])
                print("Docker Compose and HTTP proxy passed")
            finally:
                subprocess.run(["docker","compose","-p",stack,"down"],cwd=site,check=True)
    finally:
        server.terminate()
        server.wait(timeout=15)
