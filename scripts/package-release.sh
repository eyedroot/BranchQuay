#!/bin/sh
set -eu
root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
: "${APPLE_SIGNING_IDENTITY:?Set APPLE_SIGNING_IDENTITY}"
: "${APPLE_API_KEY_PATH:?Set APPLE_API_KEY_PATH}"
: "${APPLE_API_KEY:?Set APPLE_API_KEY}"
: "${APPLE_API_ISSUER:?Set APPLE_API_ISSUER}"
: "${BRANCHQUAY_UPDATE_KEY:?Set BRANCHQUAY_UPDATE_KEY}"
: "${RUNE_UPDATE_SIGN:?Set RUNE_UPDATE_SIGN}"
: "${NOTES_FILE:?Set NOTES_FILE}"
[ "$(uname -s)" = Darwin ] && [ "$(uname -m)" = arm64 ] || { echo 'macOS arm64 required' >&2; exit 1; }
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$root/target}"
version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$root/desktop/Cargo.toml" | head -1)
root_version=$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$root/Cargo.toml" | head -1)
[ -n "$version" ] && [ "$version" = "$root_version" ] || { echo 'Package versions must match' >&2; exit 1; }
case "$version" in *[!0-9.]*|'') echo 'Invalid version' >&2; exit 1;; esac
sequence=$(sed -n 's/^build=\([0-9][0-9]*\)$/\1/p' "$root/scripts/build-app.sh")
[ -n "$sequence" ] || { echo 'Missing build sequence' >&2; exit 1; }
app="$CARGO_TARGET_DIR/release/BranchQuay.app"
out="$root/target/release-assets/$version"
[ -d "$app" ] || { echo 'Build the release app first' >&2; exit 1; }
[ -x "$RUNE_UPDATE_SIGN" ] && [ -r "$NOTES_FILE" ] && [ -r "$BRANCHQUAY_UPDATE_KEY" ] || { echo 'Missing release inputs' >&2; exit 1; }
[ "$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")" = "$version" ]
[ "$(plutil -extract CFBundleVersion raw "$app/Contents/Info.plist")" = "$sequence" ]
[ "$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist")" = io.github.eyedroot.branchquay ]
[ "$(lipo -archs "$app/Contents/MacOS/BranchQuay")" = arm64 ]
[ ! -e "$out" ] || { echo 'Release output already exists' >&2; exit 1; }
mkdir -p "$out/staging" "$out/private"
stem="BranchQuay_${version}_aarch64"
codesign --force --options runtime --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$app"
codesign --verify --deep --strict "$app"
ditto -c -k --keepParent --sequesterRsrc "$app" "$out/private/submission.zip"
notarize() {
  xcrun notarytool submit "$1" --wait --key "$APPLE_API_KEY_PATH" --key-id "$APPLE_API_KEY" --issuer "$APPLE_API_ISSUER" --output-format json > "$2"
  /usr/bin/python3 -c 'import json,sys; result=json.load(open(sys.argv[1])); sys.exit(0 if result.get("status")=="Accepted" else 1)' "$2"
}
notarize "$out/private/submission.zip" "$out/private/app-notary.json"
xcrun stapler staple "$app"
xcrun stapler validate "$app"
spctl -a -t execute -v "$app"
ditto -c -k --keepParent --sequesterRsrc "$app" "$out/$stem.zip"
ditto "$app" "$out/staging/BranchQuay.app"
ln -s /Applications "$out/staging/Applications"
hdiutil create -format UDZO -srcfolder "$out/staging" -volname BranchQuay "$out/$stem.dmg"
codesign --force --timestamp --sign "$APPLE_SIGNING_IDENTITY" "$out/$stem.dmg"
notarize "$out/$stem.dmg" "$out/private/dmg-notary.json"
xcrun stapler staple "$out/$stem.dmg"
xcrun stapler validate "$out/$stem.dmg"
spctl -a -t open --context context:primary-signature -v "$out/$stem.dmg"
"$RUNE_UPDATE_SIGN" manifest --app branchquay --artifact desktop --channel stable --version "$version" --sequence "$sequence" --target "darwin-aarch64=$out/$stem.zip@https://github.com/eyedroot/BranchQuay/releases/download/v$version/$stem.zip" --key-file "$BRANCHQUAY_UPDATE_KEY" --notes-file "$NOTES_FILE" --out "$out/latest.json"
(cd "$out" && shasum -a 256 "$stem.zip" "$stem.dmg" latest.json > SHA256SUMS)
printf '%s\n' "$out"
