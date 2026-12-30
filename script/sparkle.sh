#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
version=2.11.0
sha=34940e60a4f8a0b1c3bcbb8a6ecc15a0708b55d0b667e9a3bfc732df354bb89e
mkdir -p target
archive="target/Sparkle-$version.tar.xz"
if [[ ! -f "$archive" ]]; then
    curl -fsSL --retry 3 "https://github.com/sparkle-project/Sparkle/releases/download/$version/Sparkle-$version.tar.xz" -o "$archive.tmp"
    mv "$archive.tmp" "$archive"
fi
echo "$sha  $archive" | shasum -a 256 -c -
mkdir -p target/sparkle
tar -xf "$archive" -C target/sparkle ./Sparkle.framework ./bin ./LICENSE
