#!/bin/bash
set -euo pipefail
app="${1:?Missing Watra bundle path}"
xcrun swift script/app_icon.swift assets/Watra.svg target/Watra.iconset
mkdir -p "$app/Contents/Resources"
iconutil -c icns target/Watra.iconset -o "$app/Contents/Resources/Watra.icns"
plutil -replace CFBundleIconFile -string Watra.icns "$app/Contents/Info.plist"
