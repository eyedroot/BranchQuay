#!/bin/sh
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$root/desktop/Cargo.toml" | head -1)
root_version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$root/Cargo.toml" | head -1)
[ -n "$version" ] && [ "$version" = "$root_version" ] || { echo "Package versions must match" >&2; exit 1; }
build=6
cd "$root/desktop"
profile=release
if [ "${1:-}" = --debug ]; then profile=debug; fi
if [ "$profile" = release ]; then
  if [ -z "${CARGO_ENCODED_RUSTFLAGS:-}${RUSTFLAGS:-}" ]; then
    export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=~"
  fi
  cargo build --locked --release
else
  cargo build --locked
fi
app="$CARGO_TARGET_DIR/$profile/BranchQuay.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$CARGO_TARGET_DIR/$profile/branchquay-desktop" "$app/Contents/MacOS/BranchQuay"
cp "$root/desktop/icons/icon.icns" "$app/Contents/Resources/icon.icns"
cp "$root/desktop/icons/technologies/README.md" "$app/Contents/Resources/Technology-icons.md"
rune=$("$root/scripts/rune-root.sh")
cp "$rune/LICENSE" "$app/Contents/Resources/Rune-LICENSE"
cat > "$app/Contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>BranchQuay</string>
<key>CFBundleDisplayName</key><string>BranchQuay</string>
<key>CFBundleExecutable</key><string>BranchQuay</string>
<key>CFBundleIdentifier</key><string>io.github.eyedroot.branchquay</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$build</string>
<key>CFBundleIconFile</key><string>icon</string>
<key>LSMinimumSystemVersion</key><string>13.0</string>
<key>LSApplicationCategoryType</key><string>public.app-category.developer-tools</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
/usr/bin/codesign --force --sign - --timestamp=none "$app"
/usr/bin/codesign --verify --strict "$app"
printf '%s\n' "$app"
