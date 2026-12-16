#!/bin/bash

set -euo pipefail
cd "$(dirname "$0")/.."
version=$(plutil -extract CFBundleShortVersionString raw macos/Info.plist)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo 'Expected a stable version.' >&2; exit 1; }
mkdir -p target dist
stage=$(mktemp -d "$PWD/target/dmg.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
case "$*" in
    '') kind=local ;;
    --adhoc) kind=adhoc; export SIGN_IDENTITY=- ;;
    *) echo 'Usage: bash macos/dmg.sh [--adhoc]' >&2; exit 1 ;;
esac
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/build"
name="Kanata-GUI-$version-arm64-$kind.dmg"
if [[ -e dist/$name || -L dist/$name || -e dist/$name.sha256 || -L dist/$name.sha256 ]]; then
    echo "Move the existing disk image and checksum before rebuilding." >&2
    exit 1
fi
OUT_DIR="$stage/root" bash macos/build.sh
ln -s /Applications "$stage/root/Applications"
hdiutil create -quiet -format UDZO -fs HFS+ -volname "Kanata GUI $version" -srcfolder "$stage/root" "$stage/$name"
hdiutil verify -quiet "$stage/$name"
(cd "$stage" && shasum -a 256 "$name" > "$name.sha256")
mv "$stage/$name" "$stage/$name.sha256" dist/
(cd dist && shasum -a 256 -c "$name.sha256")
