# macOS desktop releases

Use a clean Apple silicon checkout with a Developer ID Application certificate, the Apple command line tools and a notary API key. Increase both Cargo package versions and refresh both lockfiles. Increment `build` in `scripts/build-app.sh` for every published release. This number is both the bundle build number and the signed update sequence. Use a stable three-part version and a matching `vX.Y.Z` tag.

## Build and test

Run from the repository root.

```sh
export CARGO_TARGET_DIR="$PWD/target"
cargo test --locked
(cd desktop && cargo test --locked)
scripts/build-app.sh
export RUNE_UPDATE_SIGN="$(scripts/build-update-signer.sh)"
```

The signing tool comes from the same Rune revision as the app. Keep the private Ed25519 key outside the repository, restrict access to its owner and maintain a secure backup. Existing installations only trust the public key in `desktop/update-key.pub`. Changing this file alone breaks the update path for installed users.

## Package and verify

Supply the Developer ID identity in `APPLE_SIGNING_IDENTITY` and the notary credentials in `APPLE_API_KEY_PATH`, `APPLE_API_KEY` and `APPLE_API_ISSUER`. Set `BRANCHQUAY_UPDATE_KEY` to the path of the private update key. Set `NOTES_FILE` to a plain UTF-8 text file containing short public release notes. Export these variables only in the packaging environment.

```sh
scripts/package-release.sh
(cd desktop && cargo test --locked packaged_release_matches_embedded_public_key -- --ignored)
```

The script signs the app, submits it to Apple, staples the ticket and then builds the ZIP. It also signs, notarizes and staples the DMG. In `target/release-assets/X.Y.Z`, run `shasum -a 256 -c SHA256SUMS`. Verify the app from both archives with `codesign --verify --deep --strict`, `xcrun stapler validate` and `spctl -a -t execute`. Preserve the ZIP bytes after signing.

## Publication

Create a draft against the tested commit in `eyedroot/BranchQuay`. Upload exactly the DMG, ZIP, `latest.json` and `SHA256SUMS`. Keep `private/` and `staging/` local. Verify the draft asset hashes and publish it as the latest stable release. Check that [the public update feed](https://github.com/eyedroot/BranchQuay/releases/latest/download/latest.json) serves the uploaded manifest without authentication.

Exercise the previous signed build with a disposable `BRANCHQUAY_HOME` and two unused ports via `BRANCHQUAY_PORT`. Start a trusted test site, check the offered version, defer once, then download and restart. Confirm the new version, the running binary's hash, the restored site and that a second check reports no update.
