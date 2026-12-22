#!/bin/sh
set -eu

cd "$(dirname "$0")/../desktop"
cargo metadata --locked --offline --format-version 1 --filter-platform "$(rustc -vV | sed -n 's/^host: //p')" |
  python3 -c '
import json, pathlib, sys
crate = next(p for p in json.load(sys.stdin)["packages"] if p["name"] == "rune-update")
print(pathlib.Path(crate["manifest_path"]).parents[2])
'
