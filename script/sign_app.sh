#!/bin/bash
set -euo pipefail
app=${1:?Missing app}
: "${APPLE_APPLICATION:?Missing Developer ID Application}"
frameworks="$app/Contents/Frameworks"
sign() {
    codesign --force --timestamp --options runtime --sign "$APPLE_APPLICATION" "$@"
}
cef="$frameworks/Chromium Embedded Framework.framework"
for library in "$cef"/Libraries/*.dylib; do
    sign "$library"
done
sign "$cef"
for helper in "$frameworks"/*Helper*.app; do
    case "$helper" in
        *"(Renderer).app") sign --entitlements script/renderer.plist "$helper" ;;
        *) sign "$helper" ;;
    esac
done
sparkle="$frameworks/Sparkle.framework/Versions/B"
sign --preserve-metadata=entitlements "$sparkle/XPCServices/Downloader.xpc"
sign "$sparkle/XPCServices/Installer.xpc"
sign "$sparkle/Autoupdate"
sign "$sparkle/Updater.app"
sign "$sparkle"
sign --entitlements script/media.plist "$app"
codesign --verify --strict --deep --verbose=2 "$app"
codesign -dv --verbose=4 "$app" 2>&1 | grep -F "Authority=$APPLE_APPLICATION"
