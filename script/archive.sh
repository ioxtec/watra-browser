#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -m)" == arm64 ]]
: "${SPARKLE_PUBLIC_KEY:?Missing Watra public key}"
version=$(python3 script/release.py)
export WATRA_VERSION="$version" MACOSX_DEPLOYMENT_TARGET=14.0
bash script/sparkle.sh
cargo build --release --locked -p watra-desktop
for runtime in target/release/build/cef-dll-sys{/*,-*}/out/cef_macos_aarch64; do
    if [[ -d "$runtime/Chromium Embedded Framework.framework" ]]; then
        export CEF_PATH="$PWD/$runtime"
        break
    fi
done
: "${CEF_PATH:?Missing CEF runtime}"
stage=$(mktemp -d "$PWD/target/package.XXXXXXXX")
bundle-cef-app watra-desktop -o "$stage" -i com.ioxtec.watra -d Watra -v "$version"
app="$stage/Watra.app"
mv "$stage/watra-desktop.app" "$app"
# The CEF bundler always builds debug executables. Replace every one before signing.
cp target/release/watra-desktop "$app/Contents/MacOS/watra-desktop"
for helper in "$app"/Contents/Frameworks/*.app/Contents/MacOS/*; do
    [[ -f "$helper" ]]
    cp target/release/watra-desktop-helper "$helper"
done
plist="$app/Contents/Info.plist"
plutil -replace CFBundleName -string Watra "$plist"
plutil -replace CFBundleVersion -string "$version" "$plist"
plutil -replace CFBundleShortVersionString -string "$version" "$plist"
plutil -replace LSMinimumSystemVersion -string 14.0 "$plist"
plutil -insert SUFeedURL -string https://github.com/ioxtec/watra-browser/releases/latest/download/appcast.xml "$plist"
plutil -insert SUPublicEDKey -string "$SPARKLE_PUBLIC_KEY" "$plist"
for key in SUEnableAutomaticChecks SUAutomaticallyUpdate SUVerifyUpdateBeforeExtraction SURequireSignedFeed; do
    plutil -insert "$key" -bool YES "$plist"
done
plutil -insert SUScheduledCheckInterval -integer 21600 "$plist"
bash script/app_icon.sh "$app"
bash script/media_usage.sh "$app"
codesign --force --deep --sign - "$app"
ditto target/sparkle/Sparkle.framework "$app/Contents/Frameworks/Sparkle.framework"
mkdir -p "$app/Contents/Resources"
cp target/sparkle/LICENSE "$app/Contents/Resources/Sparkle-LICENSE"
codesign --force --sign - "$app"
codesign --verify --deep --strict "$app"
mv "$app" target/dist/
cd target/dist
zip="Watra-$version-macOS-arm64.zip"
ditto -c -k --sequesterRsrc --keepParent Watra.app "$zip"
shasum -a 256 "$zip" > "$zip.sha256"
if [[ -n "${GITHUB_OUTPUT:-}" ]]; then
    echo "version=$version" >> "$GITHUB_OUTPUT"
fi
