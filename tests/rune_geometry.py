"""Check the rendered geometry of controls, including the text inside each one."""

import json
import subprocess
import sys
import tempfile
from itertools import pairwise
from pathlib import Path


def centers(elements, control):
    group = next(e for e in elements if e["path"].split("/")[-1] == control)
    prefix = group["path"] + "/"
    return [
        element["rect"][1] + element["rect"][3] / 2
        for element in elements
        if element["path"] == group["path"] or element["path"].startswith(prefix)
    ]


def motion(binary, folder):
    trace = Path(folder) / "frames.jsonl"
    for reduced in (False, True):
        subprocess.run(
            [
                binary,
                "--scene",
                "incoming",
                "--size",
                "1440x900",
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
        assert len(paths) == 4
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
                assert 0 <= b[0] - a[0] < 3, "Jump or reversal on a forward edge"
                t = (b[0] - x0) / (x1 - x0)
                assert abs(b[1] - y0 - (y1 - y0) * t**2 * (3 - 2 * t)) < 0.15
        print("Traffic follows the edges without obscuring labels and stops at rest")


def main():
    binary = Path(
        sys.argv[1] if len(sys.argv) > 1 else "target/debug/branchquay-desktop"
    ).resolve()
    with tempfile.TemporaryDirectory() as folder:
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
