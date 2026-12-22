"""Check the rendered geometry of controls, including the text inside each one."""

import json
import subprocess
import sys
import tempfile
from itertools import combinations, pairwise
from pathlib import Path


def centers(elements, control):
    group = next(e for e in elements if e["path"].split("/")[-1] == control)
    prefix = group["path"] + "/"
    return [
        element["rect"][1] + element["rect"][3] / 2
        for element in elements
        if element["path"] == group["path"] or element["path"].startswith(prefix)
    ]


def collapsed_sidebar(binary, folder):
    script = Path(folder) / "sidebar.json"
    tree = Path(folder) / "sidebar-tree.json"
    for scene, theme, scale, collapse in [
        ("traffic", "light", "1", {"type": "tap", "key": "toggle-sidebar"}),
        ("developer", "dark", "2", {"type": "drag", "key": "sidebar-grip", "dx": -215, "dy": 0, "dur": 0.2}),
    ]:
        target = "project-api-feature" if scene == "developer" else "project-api"
        script.write_text(json.dumps([
            {**collapse, "t": 0.05},
            {"type": "tap", "key": target, "t": 0.35},
        ]))
        subprocess.run([
            binary, "--scene", scene, "--size", "1080x680", "--scale", scale,
            "--theme", theme, "--script", script, "--at", "0.5", "--settle", "--tree", tree,
        ], check=True, stdout=subprocess.DEVNULL)
        elements = json.loads(tree.read_text())["elements"]
        nodes = {e["key"]: e for e in elements if e.get("key")}
        left, _, width, _ = nodes["sidebar"]["rect"]
        assert "project-search" not in nodes and "project-inspector" in nodes
        for field in ("help", "label"):
            description = nodes[target][field]
            assert all(value in description for value in ("Studio API", "feature/search", "api.localhost"))
            if scene == "developer":
                assert "main" in nodes["project-api"][field]
        rows = [e for e in elements if "/project-rows/" in e["path"]]
        assert not [e["text"] for e in rows if e.get("text")]
        buttons = [e for e in rows if e["role"] == "button"]
        assert len(buttons) == (6 if scene == "developer" else 7) and "backing-rc" in nodes
        last_bottom = nodes["project-list"]["rect"][1]
        for button in buttons:
            x, y, w, h = button["rect"]
            assert button["focusable"] and w == h and h >= 32 and y >= last_bottom
            last_bottom = y + h
            assert abs(x + w / 2 - left - width / 2) < 0.51
            children = [e for e in rows if e["path"].startswith(button["path"] + "/")]
            icon, = [e for e in children if e["role"] == "icon"]
            ix, iy, iw, ih = icon["rect"]
            assert abs(ix + iw / 2 - x - w / 2) < 0.51
            assert abs(iy + ih / 2 - y - h / 2) < 0.51
            for child in children:
                cx, cy, cw, ch = child["rect"]
                assert x <= cx and y <= cy and cx + cw <= x + w and cy + ch <= y + h
        assert nodes["nav-services"]["help"] == nodes["nav-services"]["label"]
        print(f"Collapsed sidebar {theme} @{scale}x icons, tooltips and selection passed")


def destination_layout(elements, width):
    nodes = {e["key"]: e for e in elements if e.get("key")}
    badges = [
        nodes[key.replace("edge-label-", "edge-", 1)]
        for key in nodes
        if key.startswith("edge-label-")
    ]
    cards = [e for key, e in nodes.items() if key.startswith("node-")]
    assert len(badges) >= (4 if width >= 1200 else 2)
    for a, b in combinations(badges + cards + [nodes["flow-zoom-controls"]], 2):
        x, y, w, h = a["rect"]
        u, v, r, t = b["rect"]
        assert x + w <= u or u + r <= x or y + h <= v or v + t <= y, (
            width, a["key"], b["key"]
        )
    for host in ["api-main-09abcd.localhost", "api-feature-21a7bc.localhost", "api-retired.localhost"]:
        assert any(
            key.startswith("destination-") and elem.get("text") == host
            for key, elem in nodes.items()
        ), host
    assert not any("unrouted:" in (e.get("text") or "") for e in elements)
    assert nodes["failure-api-feature"]["text"] == "502"
    assert nodes["failure-unrouted:api-retired.localhost"]["text"] == "502"


def motion(binary, folder):
    trace = Path(folder) / "frames.jsonl"
    for scene, size, reduced in [
        ("incoming", "1440x900", False),
        ("incoming", "1440x900", True),
        ("destinations", "1300x850", False),
    ]:
        subprocess.run(
            [
                binary,
                "--scene",
                scene,
                "--size",
                size,
                "--scale",
                "2",
                "--fps",
                "120",
                "--frames",
                "120",
                "--trace",
                trace,
                *(["--prefer", "reduce-motion"] if reduced else []),
            ],
            check=True,
        )
        frames = [json.loads(line) for line in trace.read_text().splitlines()[1:]]
        names = {item["id"]: item["nm"] for item in frames[0]["m"]}
        paths = {i: [] for i, name in names.items() if "/flow-dot-" in name}
        if reduced:
            assert not paths and not any(f["quality"]["animating"] for f in frames)
            print("Reduced motion suppressed all traffic animation")
            continue
        assert len(paths) == (6 if scene == "destinations" else 4)
        assert not frames[-1]["quality"]["animating"], "Idle scene is still drawing"
        labels = [
            rect[1:5]
            for rect in frames[0]["e"]
            if "/edge-label-" in names.get(rect[0], "")
        ]
        assert labels
        for frame in frames:
            for i, x, y, w, h, alpha, *_ in frame.get("e", []):
                if i not in paths:
                    continue
                paths[i].append((x + w / 2, y + h / 2, alpha))
                for left, top, width, height in labels:
                    assert (
                        x + w <= left
                        or x >= left + width
                        or y + h <= top
                        or y >= top + height
                    ), f"{names[i]} covers a label at {frame['t']} ms"
        for path in paths.values():
            x0, y0, start = path[0]
            x1, y1, end = path[-1]
            assert x1 - x0 > 50 and start == end == 0
            assert len(path) > 60 and max(point[2] for point in path) == 1
            for a, b in pairwise(path):
                assert 0 <= b[0] - a[0] <= (x1 - x0) / 75, "Jump or reversal on a forward edge"
                t = (b[0] - x0) / (x1 - x0)
                assert abs(b[1] - y0 - (y1 - y0) * t**2 * (3 - 2 * t)) < 0.15
        print("Traffic follows the edges without obscuring labels and stops at rest")


def main():
    binary = Path(
        sys.argv[1] if len(sys.argv) > 1 else "target/debug/branchquay-desktop"
    ).resolve()
    with tempfile.TemporaryDirectory() as folder:
        collapsed_sidebar(binary, folder)
        motion(binary, folder)
        tree = Path(folder) / "view.json"
        controls = {
            "developer": [
                "flow-zoom-controls",
                "site-search",
                "workspace-modes",
                "nav-settings",
                "open-palette",
                "open-usage",
                "traffic-filter-1",
                "project-filters",
                "toggle-feed",
            ],
            "import-preview": [
                "import-actions",
                "import-choose",
                "import-more",
                "import-add",
            ],
            "resources": [
                "usage-range-0",
                "usage-range-1",
                "usage-range-2",
                "close-usage",
            ],
            "folders": ["browse", "manual-folder", "close-settings"],
            "warning": ["notice"],
            "destinations": [],
            "request": [
                "pin-request",
                "copy-curl",
                "close-inspector",
                "inspector-tabs",
            ],
        }
        for scene, size, theme, scale in [
            ("developer", "820x590", "dark", 1),
            ("developer", "1280x820", "light", 2),
            ("developer", "1700x960", "dark", 2),
            ("import-preview", "820x590", "dark", 1),
            ("folders", "1280x820", "light", 2),
            ("resources", "820x590", "light", 2),
            ("request", "1280x820", "dark", 1),
            ("destinations", "820x590", "dark", 1),
            ("destinations", "1300x850", "light", 2),
            ("destinations", "1920x1120", "dark", 2),
            ("warning", "820x590", "dark", 1),
            ("warning", "1280x820", "light", 2),
            ("warning", "1700x960", "dark", 2),
        ]:
            subprocess.run(
                [
                    binary,
                    "--scene",
                    scene,
                    "--size",
                    size,
                    "--theme",
                    theme,
                    "--scale",
                    str(scale),
                    "--tree",
                    tree,
                    "--settle",
                ],
                check=True,
            )
            nodes = json.loads(tree.read_text())["elements"]
            for name in controls[scene]:
                ys = centers(nodes, name)
                assert len(ys) > 1 and max(ys) - min(ys) < 0.51, (scene, size, name, ys)
            if scene == "destinations":
                destination_layout(nodes, int(size.split("x")[0]))
            if scene == "warning":
                boxes = {e["key"]: e["rect"] for e in nodes if e.get("key")}
                x, y, width, height = boxes["notice"]
                left, top, available, toolbar_height = boxes["toolbar"]
                assert x - left >= 12 and left + available - (x + width) >= 12
                assert y - (top + toolbar_height) >= 8
                assert boxes["traffic-content"][1] - (y + height) >= 8
                for child in ("notice-icon", "notice-message", "dismiss-warning"):
                    cx, cy, cw, ch = boxes[child]
                    assert x < cx and cx + cw < x + width
                    assert y < cy and cy + ch < y + height
            if scene == "developer":
                counts = [
                    e["rect"]
                    for e in nodes
                    if "/project-rows/" in e["path"]
                    and "group-" in e["path"]
                    and (e.get("text") or "").isdigit()
                ]
                assert len(counts) >= 3, (size, counts)
                edges = [x + width for x, _, width, _ in counts]
                assert max(edges) - min(edges) < 0.51, (size, edges)
                label = next(e for e in nodes if e.get("key") == "flow-zoom-percent")
                assert label["rect"][3] < 30, "Text stretched to the full button height"
            print(
                f"{scene} {size} {theme} @{scale}x controls and text center alignment passed"
            )


if __name__ == "__main__":
    main()
