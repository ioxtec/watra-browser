#!/usr/bin/env bash
set -euo pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export CARGO_TARGET_DIR="$ROOT_DIR/target"
export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
find_cef_runtime() {
    if [ -n "${CEF_PATH:-}" ]; then
        return
    fi
    for candidate in "$ROOT_DIR"/target/debug/build/cef-dll-sys{/*,-*}/out/cef_macos_aarch64; do
        if [ -d "$candidate/Chromium Embedded Framework.framework" ]; then
            export CEF_PATH="$candidate"
            return
        fi
    done
}
find_cef_runtime
cd "$ROOT_DIR"
cargo build --locked --package watra-desktop
find_cef_runtime
if [ -z "${CEF_PATH:-}" ]; then
    echo "CEF runtime not found. Build the CEF runtime first or set CEF_PATH." >&2
    exit 1
fi
bundle-cef-app watra-desktop -o "$ROOT_DIR/target/watra" -i com.ioxtec.watra -d 'Watra'
APP_BUNDLE="$ROOT_DIR/target/watra/watra-desktop.app"
# AppKit uses the bundle name for the application menu.
/usr/bin/plutil -replace CFBundleName -string Watra "$APP_BUNDLE/Contents/Info.plist"
package_id=$(cargo pkgid --locked --package watra-desktop)
version="${package_id##*#}"
version="${version##*@}"
/usr/bin/plutil -replace CFBundleShortVersionString -string "$version" "$APP_BUNDLE/Contents/Info.plist"
bash script/app_icon.sh "$APP_BUNDLE"
codesign --force --deep --sign - "$APP_BUNDLE"
if [ "${1:-}" != --build-only ]; then
    if [ "${1:-}" = --normal-profile ]; then
        open "$APP_BUNDLE"
    else
        # Ad-hoc signatures change after every rebuild. Use a separate
        # development profile so Chromium's mock keychain cannot touch
        # cookies encrypted by the real macOS Keychain.
        open -n "$APP_BUNDLE" --args --watra-dev-profile
    fi
fi
