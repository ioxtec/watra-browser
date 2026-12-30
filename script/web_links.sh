#!/usr/bin/env bash
set -euo pipefail
# Advertise support to Launch Services without changing the user's default.
plutil -replace CFBundleURLTypes -json '[{"CFBundleURLName":"Web links","CFBundleTypeRole":"Viewer","CFBundleURLSchemes":["http","https"]}]' "$1/Contents/Info.plist"
