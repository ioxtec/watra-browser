#!/bin/bash
# Build a local installer without publishing a release or creating an update ZIP.
set -euo pipefail
cd "$(dirname "$0")/.."
export PATH="$HOME/.cargo/bin:$PATH"
: "${SPARKLE_PUBLIC_KEY:?Use the public key from a verified Watra release}"
: "${APPLE_APPLICATION:?Missing Developer ID Application identity}"
out=${1:-target/dist}
mkdir -p "$out" target/apps.noindex
out=$(cd "$out" && pwd)
work=$(mktemp -d "$PWD/target/apps.noindex/installer.XXXXXXXX")
trap 'rm -rf "$work"' EXIT
bash script/archive.sh --app-only "$work"
app="$work/Watra.app"
version=$(plutil -extract CFBundleShortVersionString raw "$app/Contents/Info.plist")
image="Watra-$version-macOS-arm64.dmg"
bash script/sign_app.sh "$app"
bash script/installer.sh "$app" "$out"
cd "$out"
shasum -a 256 "$image" > "$image.sha256"
echo "Signed local disk image (not notarized): $out/$image"
