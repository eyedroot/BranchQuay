"""Check settings alignment after resizing with the Rune preview input path."""

import json
import subprocess
import sys
import tempfile
from pathlib import Path

BINARY = Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/branchquay-desktop").resolve()
TABS = {
    "appearance": "Appearance",
    "flow": "Flow",
    "runtime": "Runtime",
    "services": "Services",
    "folders": "Folders",
    "mcp": "Mcp",
    "status": "Status",
    "shortcuts": "Shortcuts",
}


def close(a, b):
    return abs(a - b) <= 1.1


def render(directory, tab, dx):
    script = directory / "input.json"
    tree = directory / "tree.json"
    script.write_text(json.dumps([
        {"type": "tap", "key": f"settings-{tab}", "t": 0.05},
        {"type": "drag", "key": "resize-settings", "dx": dx, "dy": -78 if dx < 0 else 55,
         "t": 0.3, "dur": 0.2},
    ]))
    subprocess.run([
        BINARY, "--scene", "settings", "--size", "1600x1000", "--scale", "1",
        "--script", script, "--at", "0.7", "--settle", "--tree", tree,
    ], check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    elements = json.loads(tree.read_text())["elements"]
    return elements, {e["key"]: e for e in elements if e.get("key")}


def check(elements, nodes, tab, expected_width):
    sheet = nodes["sheet-Settings"]["rect"]
    scroll = nodes[f"settings-scroll-{TABS[tab]}"]["rect"]
    title = nodes["settings-title"]["rect"]
    close_button = nodes["close-settings"]["rect"]
    body = nodes[f"settings-body-{TABS[tab]}"]["rect"]
    x, y, w, h = sheet
    sx, sy, sw, sh = scroll
    assert close(w, expected_width), (tab, "width", sheet)
    assert close(sx, x + 198) and close(sx + sw, x + w - 18), (tab, "body", sheet, scroll)
    assert close(body[0], sx) and close(body[2], sw), (tab, "content", body, scroll)
    assert close(sy + sh, y + h - 18), (tab, "bottom", sheet, scroll)
    assert close(title[0], sx), (tab, "title", title, scroll)
    assert close(title[1] + title[3] / 2, close_button[1] + close_button[3] / 2)
    aligned = {
        "appearance": ["select-ui-font", "select-mono-font", "select-font-size", "appearance-motion"],
        "flow": ["select-rows", "graph-grid-toggle", "motion-toggle", "otlp-toggle"],
        "runtime": ["select-idle"],
        "services": ["open-services", "engine-refresh"],
        "mcp": ["copy-mcp"],
        "folders": ["remove-~/Projects", "remove-~/Sandboxes"],
        "status": ["check-git", "check-dotnet"],
        "shortcuts": [f"restore-key-{i}" for i in range(4)],
    }
    for key in aligned[tab]:
        left, _, width, _ = nodes[key]["rect"]
        assert close(left + width, sx + sw - 12), (tab, key, left, width, scroll)
    assert close(close_button[0] + close_button[2], x + w - 18), (tab, "close", sheet, close_button)
    prefix = nodes[f"settings-scroll-{TABS[tab]}"]["path"] + "/"
    for item in elements:
        if not item["path"].startswith(prefix) or item.get("role") not in ("button", "switch"):
            continue
        ix, iy, iw, ih = item["rect"]
        assert ix >= sx - 1.1 and ix + iw <= sx + sw + 1.1, (tab, item.get("key"), item["rect"], scroll)
    if tab == "folders":
        assert "folder-divider-1" in nodes and "folder-divider-2" not in nodes


def main():
    with tempfile.TemporaryDirectory(prefix="branchquay-settings-geometry-") as work:
        directory = Path(work)
        for width, drag in [(716, -57), (1050, 110)]:
            alignments = []
            for tab in TABS:
                elements, nodes = render(directory, tab, drag)
                check(elements, nodes, tab, width)
                alignments.append((nodes["settings-title"]["rect"][0], nodes["settings-title"]["rect"][1],
                                   nodes["close-settings"]["rect"][0], nodes["close-settings"]["rect"][1]))
            assert all(all(close(a, b) for a, b in zip(alignments[0], row)) for row in alignments), (width, alignments)
            print(f"Settings tabs aligned at {width} points")


if __name__ == "__main__":
    main()
