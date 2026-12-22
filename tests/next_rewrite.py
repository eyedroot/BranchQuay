"""Run a real Next 16 proxy rewrite with NEXT_MODULES pointing at installed Next/React dependencies."""

import json
import os
import subprocess
import tempfile
from pathlib import Path

from desktop import api as call, check_ports, wait_until

port = int(os.environ.get("BRANCHQUAY_TEST_PORT", "48953"))
modules = Path(os.environ["NEXT_MODULES"]).resolve(strict=True)
assert (modules / "next/dist/bin/next").is_file()


def api(action, body=None):
    return call(action, body, port=port)


def exercise(work):
    folder = work / "store"
    web, backend = folder / "web", folder / "api"
    (web / "pages").mkdir(parents=True)
    backend.mkdir()
    (backend / "index.html").write_text("catalog-ok")
    dependencies = web / "node_modules"
    (dependencies / ".bin").mkdir(parents=True)
    (dependencies / ".bin/next").symlink_to((modules / "next/dist/bin/next").resolve())
    for package in ["next", "react", "react-dom"]:
        (dependencies / package).symlink_to((modules / package).resolve(), target_is_directory=True)
    (web / "package.json").write_text(json.dumps({
        "name": "web", "scripts": {"dev": "next dev -p 3000 --webpack"},
        "dependencies": {"next": "*", "react": "*", "react-dom": "*"},
    }))
    (web / "proxy.js").write_text("""
import { NextResponse } from 'next/server';
export function proxy(request) {
  if (request.nextUrl.pathname !== '/') return NextResponse.next();
  const url = request.nextUrl.clone();
  url.pathname = '/landing';
  url.searchParams.set('v', 'a');
  return NextResponse.rewrite(url);
}
""")
    api("add", {"path": str(folder), "depth": 1})
    projects = {p["name"]: p for p in api("state")["projects"]}
    frontend, catalog = projects["web"], projects["api"]
    (web / "pages/landing.js").write_text("""
export async function getServerSideProps({query}) {
  const data = await (await fetch(%s)).text();
  return {props: {message: query.v + '-' + data}};
}
export default function Landing({message}) { return <div>{message}</div>; }
""" % json.dumps(catalog["url"]))
    for p in [catalog, frontend]:
        api("trust", {"id": p["id"]})
    response = subprocess.run([
        "curl", "-q", "--noproxy", "*", "--fail", "--silent", "--show-error",
        "--cacert", work / "profile/ca.pem", "--max-time", "60",
        "--resolve", f"{frontend['domain']}:{port + 1}:127.0.0.1", frontend["url"] + "/",
    ], capture_output=True)
    if response.returncode or b"a-catalog-ok" not in response.stdout:
        print(response.stderr.decode()[:160])
        print(api("logs/" + frontend["id"])["logs"][-850:])
        raise AssertionError("Next did not render the internal landing rewrite")
    events = api("state")["events"]
    assert any(e["to"] == catalog["id"] and e["from"] == frontend["id"] and e["status"] == 200
               for e in events), [(e["from"], e["to"], e["status"]) for e in events]
    print("Next.js HTTPS rewrite, SSR response, server-side fetch source and dynamic port passed")


with tempfile.TemporaryDirectory(dir=Path.home()) as folder:
    work = Path(folder)
    check_ports(port)
    process = subprocess.Popen(["target/debug/branchquay", "--port", str(port), "serve"],
                               env=dict(os.environ, BRANCHQUAY_HOME=str(work / "profile"),
                                        NEXT_TELEMETRY_DISABLED="1"))
    try:
        wait_until(lambda: (work / "profile/ca.pem").is_file(), 10)
        exercise(work)
    finally:
        process.terminate()
        process.wait(timeout=20)
    check_ports(port)
