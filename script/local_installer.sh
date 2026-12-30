#!/bin/bash
# Build a local installer without publishing a release or creating an update ZIP.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
: "${SPARKLE_PUBLIC_KEY:?Use the public key from a verified Watra release}"
: "${APPLE_APPLICATION:?Missing Developer ID Application identity}"
: "${APPLE_INSTALLER:?Missing Developer ID Installer identity}"
out=${1:-target/dist}
mkdir -p "$out" target/apps.noindex
out=$(cd "$out" && pwd)
work=$(mktemp -d "$PWD/target/apps.noindex/installer.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
bash script/archive.sh --app-only "$work"
app="$work/Watra.app"
version=$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")
pkg="Watra-$version-macOS-arm64.pkg"
bash script/sign_app.sh "$app"
bash script/installer.sh "$app" "$work"
mkdir "$work/signed"
productsign --timestamp --sign "$APPLE_INSTALLER" "$work/$pkg" "$work/signed/$pkg"
cd "$work/signed"
pkgutil --check-signature "$pkg"
shasum -a 256 "$pkg" > "$pkg.sha256"
mv "$pkg" "$pkg.sha256" "$out/"
echo "Signed local installer (not notarized): $out/$pkg"
