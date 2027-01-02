#!/bin/bash
# Run only on a fresh macOS GitHub-hosted runner.
set -euo pipefail
umask 077
: "${APPLE_P12_BASE64:?}" "${APPLE_P12_PASSWORD:?}" "${APPLE_KEY_BASE64:?}"
: "${APPLE_KEY_ID:?}" "${APPLE_ISSUER_ID:?}" "${RUNNER_TEMP:?}"
[[ "$GITHUB_REF" == refs/heads/main && "$GITHUB_ACTIONS" == true ]]
version=${1:?Missing version}
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]
work=$(mktemp -d "$RUNNER_TEMP/apple.XXXXXXXX")
chain="$work/release.keychain-db"
cleanup() {
    security delete-keychain "$chain" >/dev/null 2>&1 || true
    rm -rf "$work"
}
trap cleanup EXIT
password=$(openssl rand -hex 32)
security create-keychain -p "$password" "$chain"
security set-keychain-settings -lut 7200 "$chain"
security unlock-keychain -p "$password" "$chain"
security list-keychains -d user -s "$chain" "$HOME/Library/Keychains/login.keychain-db"
printf %s "$APPLE_P12_BASE64" | base64 -D > "$work/sign.p12"
printf %s "$APPLE_KEY_BASE64" | base64 -D > "$work/auth.p8"
security import "$work/sign.p12" -k "$chain" -P "$APPLE_P12_PASSWORD" -T /usr/bin/codesign
unset APPLE_P12_BASE64 APPLE_P12_PASSWORD APPLE_KEY_BASE64
rm "$work/sign.p12"
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$chain" >/dev/null
identity() {
    security find-identity -v -p basic "$chain" | awk -F '"' -v prefix="Developer ID $1: " -v team="($APPLE_TEAM_ID)" '
        index($2,prefix)==1 && index($2,team) {print $2; count++}
        END {if (count!=1) exit 1}'
}
APPLE_APPLICATION=$(identity Application)
export APPLE_APPLICATION
notarize() {
    xcrun notarytool submit "$1" --key "$work/auth.p8" --key-id "$APPLE_KEY_ID" \
        --issuer "$APPLE_ISSUER_ID" --wait --timeout 40m --output-format json > "$work/result.json"
    cat "$work/result.json"
    [[ "$(plutil -extract status raw "$work/result.json")" == Accepted ]]
}
staple() {
    xcrun stapler staple "$1"
    xcrun stapler validate "$1"
}
umask 022
name=Watra
out=target/dist
app="$out/$name.app"
stem="$name-$version-macOS-arm64"
./script/sign_app.sh "$app"
ditto -c -k --keepParent "$app" "$work/submission.zip"
notarize "$work/submission.zip"
staple "$app"
spctl --assess --type execute --verbose=2 "$app"
./script/installer.sh "$app" "$out"
notarize "$out/$stem.dmg"
staple "$out/$stem.dmg"
codesign --verify --strict "$out/$stem.dmg"
spctl --assess --type open --context context:primary-signature --verbose=2 "$out/$stem.dmg"
python3 -B script/verify_dmg.py "$out/$stem.dmg" "$app"
cd "$out"
ditto -c -k --sequesterRsrc --keepParent "$name.app" "$work/final.zip"
mv "$work/final.zip" "$stem.zip"
ditto -x -k "$stem.zip" "$work/check"
codesign --verify --deep --strict "$work/check/$name.app"
xcrun stapler validate "$work/check/$name.app"
for file in "$stem.zip" "$stem.dmg"; do
    shasum -a 256 "$file" > "$file.sha256"
    shasum -a 256 -c "$file.sha256"
done
