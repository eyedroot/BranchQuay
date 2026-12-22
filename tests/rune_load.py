"""Sample an isolated Rune preview under a steady stream of local proxy requests."""

import http.client
import json
import os
import ssl
import statistics
import subprocess
import tempfile
import threading
import time
from http.server import ThreadingHTTPServer
from pathlib import Path

from rune_live import PORT, Desktop, Upstream, api

from desktop import check_ports, site_address, wait_until


def rss_mib(pid):
    return int(subprocess.check_output(["ps", "-o", "rss=", "-p", str(pid)])) / 1024


def cpu_seconds(pid):
    elapsed = subprocess.check_output(["ps", "-o", "time=", "-p", str(pid)], text=True)
    seconds = 0
    for part in elapsed.strip().split(":"):
        seconds = seconds * 60 + float(part)
    return seconds


def exercise(app, home, folder, seconds, rate, rows, motion):
    app.call("hello")
    api("add", {"path": str(folder), "depth": 0})
    (site,) = api("state")["projects"]
    api("trust", {"id": site["id"]})
    api("start", {"id": site["id"]})
    api("capture", {"enabled": True})
    app.expect("node-" + site["id"])
    context = ssl.create_default_context(cafile=str(home / "ca.pem"))
    url = site_address(site, PORT)
    client = http.client.HTTPSConnection(
        "localhost", url.port or 443, context=context, timeout=5
    )
    headers = {
        "Content-Type": "application/json",
        "Host": url.netloc,
    }
    timings, memory, tree_times, markers = [], [], [], []
    cpu_start = cpu_seconds(app.process.pid)
    start = time.monotonic()
    index = 0
    try:
        while time.monotonic() < start + seconds:
            tick = time.monotonic()
            client.request(
                "POST", f"/orders/{index}", b'{"category":"widgets"}', headers
            )
            response = client.getresponse()
            assert response.status == 201 and b"demo-product" in response.read()
            timings.append((time.monotonic() - tick) * 1000)
            index += 1
            if time.monotonic() - start >= len(memory) + 1:
                memory.append(round(rss_mib(app.process.pid), 1))
                before = time.monotonic()
                elements = app.elements()
                tree_times.append((time.monotonic() - before) * 1000)
                markers.append(
                    sum(
                        str(el.get("key", "")).removeprefix("flow-").isdigit()
                        for el in elements
                    )
                )
                assert any(el.get("key") == "flow-graph" for el in elements)
            time.sleep(max(0, start + index / rate - time.monotonic()))
        end = time.monotonic()
        cpu = cpu_seconds(app.process.pid) - cpu_start
        state = api("state")
        assert len(state["events"]) == min(index, max(rows, 80))
        assert state["events"][0]["id"] == index
        app.expect(f"request-{index}")
        wait_until(lambda: api("state")["events"][0]["complete"], 5)
        if os.getenv("CHECK_MOTION_LIMITS", "1") == "1":
            if motion:
                assert 1 <= max(markers) <= 3, markers
            else:
                assert not any(markers), markers
        time.sleep(2)
        print(
            json.dumps(
                {
                    "requests": index,
                    "rate": round(index / (end - start), 1),
                    "history": len(state["events"]),
                    "peak_markers": max(markers),
                    "average_cpu_percent": round(100 * cpu / (end - start), 1),
                    "sampled_peak_rss_mib": max(memory),
                    "proxy_p95_ms": round(statistics.quantiles(timings, n=20)[18], 1),
                    "inspect_p95_ms": round(
                        statistics.quantiles(tree_times, n=20)[18], 1
                    ),
                    "rss_mib": memory,
                    "rss_at_rest_mib": round(rss_mib(app.process.pid), 1),
                }
            ),
            flush=True,
        )
    finally:
        client.close()
        api("stop", {"id": site["id"]})


def main():
    seconds = int(os.getenv("BRANCHQUAY_LOAD_SECONDS", "60"))
    rate = int(os.getenv("BRANCHQUAY_LOAD_RPS", "60"))
    rows = int(os.getenv("BRANCHQUAY_LOAD_ROWS", "30"))
    motion = os.getenv("BRANCHQUAY_LOAD_MOTION", "1") == "1"
    assert 10 <= seconds <= 140 and 10 <= rate <= 300
    assert 1 <= rows <= 300
    with tempfile.TemporaryDirectory() as work:
        home = Path(work).resolve() / "profile"
        home.mkdir()
        (home / "desktop.json").write_text(
            json.dumps({"row_count": rows, "motion": motion})
        )
        root = home.parent / "sample"
        root.mkdir()
        with ThreadingHTTPServer(("127.0.0.1", 0), Upstream) as server:
            (root / "branchquay.toml").write_text(
                f'[services.api]\nruntime="external"\nport={server.server_port}\n'
            )
            app = Desktop(home)
            threading.Thread(target=server.serve_forever, daemon=True).start()
            try:
                exercise(app, home, root, seconds, rate, rows, motion)
            finally:
                app.close()
                server.shutdown()
        check_ports(PORT)


if __name__ == "__main__":
    main()
