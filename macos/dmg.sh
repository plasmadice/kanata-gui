#!/bin/bash
# Local builds only. Never upload the ad-hoc image to GitHub Releases.
set -euo pipefail
cd "$(dirname "$0")/.."
version=$(plutil -extract CFBundleShortVersionString raw macos/Info.plist)
[[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo 'Expected a stable version.' >&2; exit 1; }
mkdir -p target dist
stage=$(mktemp -d "$PWD/target/dmg.XXXXXXXX")
trap 'rm -rf "$stage"' EXIT
name="Kanata-GUI-$version-arm64-local.dmg"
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
