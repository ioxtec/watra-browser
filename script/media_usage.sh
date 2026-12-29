#!/usr/bin/env bash
set -euo pipefail
plist="$1/Contents/Info.plist"
plutil -replace NSCameraUsageDescription -string "Watra uses the camera for websites you allow, such as video calls." "$plist"
plutil -replace NSMicrophoneUsageDescription -string "Watra uses the microphone for websites you allow, such as voice calls." "$plist"
plutil -replace NSLocationUsageDescription -string "Watra shares your location with websites you allow." "$plist"
