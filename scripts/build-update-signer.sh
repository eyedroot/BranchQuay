#!/bin/sh
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
cd "$root/desktop"
rune=$("$root/scripts/rune-root.sh")
# Isolate the upstream tool from unrelated Rune workspace packages.
python3 - "$rune" "$CARGO_TARGET_DIR" <<'PY'
import json, pathlib, sys
crates = pathlib.Path(sys.argv[1]) / "crates"
tool = pathlib.Path(sys.argv[2]) / "update-signer"
tool.mkdir(parents=True, exist_ok=True)
def path(relative):
    return json.dumps(str(crates / relative))
(tool / "Cargo.toml").write_text(f'''
[workspace]
[package]
name = "branchquay-signing-tool"
version = "0.1.0"
edition = "2024"
[[bin]]
name = "rune-update-sign"
path = {path("rune-update/src/bin/rune_update_sign.rs")}
[dependencies]
rune-update = {{ path = {path("rune-update")}, default-features = false, features = ["manifest-sign"] }}
rune-base64 = {{ path = {path("rune-base64")} }}
''')
PY
cargo build --offline --manifest-path "$CARGO_TARGET_DIR/update-signer/Cargo.toml"
printf '%s\n' "$CARGO_TARGET_DIR/debug/rune-update-sign"
