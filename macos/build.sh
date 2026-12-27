#!/bin/bash
set -euo pipefail
cd "$(dirname "$0")/.."
[[ $(uname -m) == arm64 && $(uname) == Darwin ]] || { printf '%s\n' 'Build on Apple Silicon.' >&2; exit 1; }
export MACOSX_DEPLOYMENT_TARGET=14.0
app="${OUT_DIR:-dist}/Kanata GUI.app"
bin="$app/Contents/MacOS"
resources="$app/Contents/Resources"
if [[ -e "$app" || -L "$app" ]]; then
    echo "Output exists: $app. Use a fresh OUT_DIR to avoid overwriting an installed bundle." >&2
    exit 1
fi
mkdir -p "$bin" "$resources"
cp LICENSE ThirdPartyNotices.txt "$resources/"
xcrun swift macos/DrawIcons.swift target/icons
for icon in {Sakura,Ink,Pearl,Pixel}{,Paused}; do
    iconutil -c icns "target/icons/$icon.iconset" -o "$resources/$icon.icns"
done
cp macos/Info.plist "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
cargo build --locked --release --bin kg-control
cp target/release/kg-control "$bin/kg-control"
# Strip linker paths on the final executables only, before signing and hashing.
xcrun strip -S "$bin/kg-control"
identity="${SIGN_IDENTITY:--}"
codesign -f --sign "$identity" --options runtime --identifier dev.kanata-gui.control "$bin/kg-control"
KG_CONTROL_SHA=$(shasum -a 256 "$bin/kg-control" | cut -d ' ' -f1)
export KG_CONTROL_SHA
cargo build --locked --release --lib
xcrun swiftc -file-prefix-map "$HOME=/build" -swift-version 5 -parse-as-library -Osize -target arm64-apple-macosx14.0 -import-objc-header macos/Bridge.h macos/App.swift macos/GUIUpdater.swift macos/GUIInstaller.swift macos/KanataUpdates.swift macos/IconSelection.swift macos/OnboardingTools.swift macos/Privacy.swift target/release/libkanata_gui.a -o "$bin/KanataGUI"
xcrun strip -S "$bin/KanataGUI"
codesign -f --sign "$identity" --options runtime "$app"
codesign --verify --deep --strict --verbose=2 "$app"
[[ "$(shasum -a 256 "$bin/kg-control" | cut -d ' ' -f1)" == "$KG_CONTROL_SHA" ]]
du -sh "$app"