#!/bin/bash
# Build a read-only Finder disk image from a signed Watra bundle.
set -euo pipefail
app=${1:-target/dist/Watra.app}
out=${2:-$(dirname "$app")}
plist="$app/Contents/Info.plist"
[[ ! -L "$app" && $(plutil -extract CFBundleIdentifier raw "$plist") == com.ioxtec.watra ]]
version=$(plutil -extract CFBundleShortVersionString raw "$plist")
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
[[ $(plutil -extract CFBundleVersion raw "$plist") == "$version" ]]
codesign --verify --deep --strict "$app"
mkdir -p "$out"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT
root="$stage/root"
mkdir "$root"
ditto "$app" "$root/Watra.app"
ln -s /Applications "$root/Applications"
cp "$(dirname "$0")/../assets/Watra.dmg-layout" "$root/.DS_Store"
image="Watra-$version-macOS-arm64.dmg"
hdiutil create -quiet -volname Watra -fs HFS+ -format UDZO -srcfolder "$root" "$stage/$image"
if [[ -n ${APPLE_APPLICATION:-} ]]; then
    codesign --timestamp --sign "$APPLE_APPLICATION" "$stage/$image"
    codesign --verify --strict "$stage/$image"
elif [[ ${APPLE_RELEASE:-} == 1 ]]; then
    echo "Missing Developer ID Application identity for the release image" >&2
    exit 1
fi
python3 -B "$(dirname "$0")/verify_dmg.py" "$stage/$image" "$app"
mv "$stage/$image" "$out/$image"
echo "Disk image: $out/$image"
