"""Exercise native controls against a disposable project with a manual worker."""

import http.client
import json
import ssl
import sys
import tempfile
from pathlib import Path

from rune_live import PORT, Desktop, api

from desktop import check_ports, site_address, wait_until


def key(app, name, *, command=False, shift=False):
    app.call(
        "input", event={"type": "key", "name": name, "cmd": command, "shift": shift}
    )


def enter(app, text):
    app.call("input", event={"type": "type", "text": text})


def project(project_id):
    return next(p for p in api("state")["projects"] if p["id"] == project_id)


def check_controls(app, home, root):
    api("add", {"path": str(root), "depth": 0})
    sites = api("state")["projects"]
    parent = next(p for p in sites if not p.get("worker_of"))
    worker = next(p for p in sites if p.get("worker_of"))
    site_id, job_id = parent["id"], worker["id"]
    assert worker["worker_of"] == site_id and not worker["url"] and not worker["domain"]
    app.expect(f"project-{site_id}")
    assert not app.has(f"project-{job_id}")
    key(app, "b", command=True)
    assert not app.has("project-search")
    key(app, "b", command=True)
    app.expect("project-search")
    app.tap("open-idle")
    app.tap("select-idle")
    app.call("input", event={"type": "menu-pick", "id": "idle-30"})
    wait_until(lambda: project(site_id)["idle_effective"] == 30, 6)
    app.tap("close-settings")
    key(app, ",", command=True)
    app.expect("sheet-Settings")
    app.tap("settings-appearance")
    app.tap("theme-5")
    app.tap("select-ui-font")
    app.call("input", event={"type": "menu-pick", "id": "ui-font-1"})
    app.tap("select-mono-font")
    app.call("input", event={"type": "menu-pick", "id": "mono-font-2"})
    app.tap("appearance-dense")
    app.tap("lang-ko")
    app.tap("settings-status")
    app.expect("check-git")
    app.tap("recheck-tools")
    app.expect("check-supabase")
    app.tap("settings-mcp")
    app.expect("copy-mcp")
    assert str(PORT) in str(app.elements())
    app.tap("settings-shortcuts")
    app.tap("bind-0")
    key(app, "j", command=True)
    app.tap("close-settings")
    key(app, "j", command=True)
    app.expect("palette-input")
    app.expect(f"palette-{site_id}")
    assert not app.has(f"palette-{job_id}")
    enter(app, parent["name"])
    app.expect(f"palette-{site_id}")
    key(app, "Enter")
    app.expect("project-inspector")
    assert app.has("flow-graph") and app.has("requests")
    app.tap("project-action")
    app.tap("trust-only")
    wait_until(lambda: project(site_id)["trusted"], 5)
    assert not project(site_id)["running"]
    app.tap("open-env")
    app.expect("env-content")
    app.expect("env-location")
    assert str(root) in str(app.elements())
    enter(app, "WORKSPACE_DEMO=one")
    key(app, "s", command=True)
    saved = root / ".env.local"
    wait_until(lambda: saved.exists() and saved.read_text() == "WORKSPACE_DEMO=one", 6)
    wait_until(lambda: not app.has("env-save-row"), 5)
    app.expect("env-content")
    key(app, "f", command=True)
    enter(app, "WORKSPACE_DEMO")
    key(app, "Enter")
    enter(app, "UNSAVED")
    fields = {item.get("key"): item for item in app.elements()}
    app.tap("env-close")
    app.tap("env-discard")
    assert fields["env-content"]["text"] == "UNSAVED=one"
    assert fields["env-search"]["rect"][2] >= 180
    assert saved.read_text() == "WORKSPACE_DEMO=one"
    dotenv = root / ".env"
    content = "".join(f"DEMO_{i}=value_{i}\n" for i in range(200))
    dotenv.write_text(content)
    app.tap("open-env")
    app.expect("env-content")
    app.expect("env-scroll")
    key(app, "f", command=True)
    enter(app, "value_199")
    key(app, "Enter")

    def last_match_visible():
        rows = {item.get("key"): item for item in app.elements()}
        _, y, _, height = rows["env-content"]["rect"]
        _, top, _, viewport = rows["env-scroll"]["rect"]
        return rows["env-content"]["focused"] and y + height <= top + viewport + 48

    wait_until(last_match_visible, 3)
    enter(app, "수정")
    app.tap("env-save")
    wait_until(lambda: dotenv.read_text() == content.replace("value_199", "수정"), 6)
    app.expect("env-content")
    app.tap("env-show")
    assert not app.has("env-content") and "value_198" not in str(app.elements())
    app.tap("env-show")
    app.expect("env-content")
    example = root / ".env.example"
    example.write_text("SAMPLE=template\n")
    app.tap("env-.env.example")
    wait_until(lambda: "SAMPLE=template" in str(app.elements()), 5)
    key(app, "f", command=True)
    enter(app, "template")
    key(app, "Enter")
    enter(app, "changed")
    key(app, "s", command=True)
    assert not app.has("env-save")
    assert "SAMPLE=template" in str(app.elements())
    assert example.read_text() == "SAMPLE=template\n"
    app.tap("env-.env")
    wait_until(lambda: "value_198" in str(app.elements()), 5)
    app.tap("env-close")
    assert saved.read_text() == "WORKSPACE_DEMO=one"
    app.tap("project-action")
    wait_until(lambda: project(site_id)["running"], 5)
    assert not project(job_id)["running"]
    app.tap(f"worker-toggle-{job_id}")
    app.tap("confirm-trust")
    wait_until(lambda: project(job_id)["running"], 8)
    app.tap(f"worker-log-{job_id}")
    wait_until(lambda: "Demo task ready" in str(app.elements()), 10)
    app.tap("close-log")
    app.tap(f"worker-toggle-{job_id}")
    wait_until(lambda: not project(job_id)["running"], 8)
    url = site_address(parent, PORT)
    client = http.client.HTTPSConnection(
        "localhost",
        url.port or 443,
        timeout=6,
        context=ssl.create_default_context(cafile=str(home / "ca.pem")),
    )
    try:
        worker_host = "worker.localhost" + (f":{url.port}" if url.port else "")
        client.request("GET", "/", headers={"Host": worker_host})
        response = client.getresponse()
        assert response.status >= 400
        response.read()
    finally:
        client.close()
    assert not project(job_id)["running"] and project(site_id)["running"]
    key(app, "m", command=True, shift=True)
    app.expect("sheet-Usage")
    key(app, "Escape")
    app.tap("project-action")
    wait_until(lambda: not project(site_id)["running"], 8)
    print(
        "Workspace selection, shortcut editing, idle override, file save/discard, worker controls and log dialog passed"
    )


def main():
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder).resolve() / "studio"
        root.mkdir()
        home = root.parent / "profile"
        (root / "worker.py").write_text(
            'import time\nprint("Demo task ready", flush=True)\ntime.sleep(60)\n'
        )
        command = json.dumps([sys.executable, "worker.py"])
        (root / "branchquay.toml").write_text(
            '[services.api]\nruntime="external"\nport=52323\n'
            f'[services.consumer]\nworker_of="api"\ndomain="worker.localhost"\ncommand={command}\n'
        )
        app = Desktop(home)
        try:
            app.call("hello")
            check_controls(app, home, root)
        finally:
            app.close()
        check_ports(PORT)
        app = Desktop(home)
        try:
            app.call("hello")
            app.expect("project-search")
            assert api("state")["idle_minutes"] == 30
            assert (home / "desktop-language").read_text() == "ko"
            preferences = json.loads((home / "desktop.json").read_text())
            assert preferences["theme"] == 5
            assert preferences["font_family"] == 1
            assert preferences["mono_family"] == 2
            assert preferences["dense"]
            key(app, "j", command=True)
            app.expect("palette-input")
            print(
                "Theme, fonts, compact rows, language and shortcut restored on launch"
            )
        finally:
            app.close()
        check_ports(PORT)


if __name__ == "__main__":
    main()
