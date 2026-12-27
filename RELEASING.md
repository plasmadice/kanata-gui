# Stable macOS releases

Target: `plasmadice/kanata-gui`, stable tags `vMAJOR.MINOR.PATCH` only. No nightly builds, auto-publishing or automatic installation. Retain older DMGs and checksums for manual recovery. Use the ad-hoc process until Developer ID distribution is available. Never upload a `-local` build.

## In-app GUI updates

Follow the [GUI update contract](docs/gui-updater.md) before publishing. A new in-app install requires an **immutable** stable GitHub release with the final ad-hoc DMG uploaded before publication. Keep the existing SHA-256 sidecar. No automatic publishing.

## Local qualification

Use an Apple Silicon test Mac with a logged-in test account. Set `PREVIOUS` to the absolute path of a **trusted** previous `Kanata GUI.app` outside the build folder. Use the genuine last stable artifact when available. Installer and driver tests require a separate disposable machine.

```sh
set -eu
cargo fmt --check
cargo clippy --all-targets --locked -- -D warnings
cargo test --locked
python3 tests/control.py
python3 tests/permission_pause.py
python3 tests/update.py
xcrun swiftc -swift-version 5 -parse-as-library -warnings-as-errors macos/KanataUpdates.swift tests/Updates.swift -o target/update-tests
target/update-tests
xcrun --sdk macosx swiftc -swift-version 5 -parse-as-library -warnings-as-errors macos/GUIUpdater.swift macos/GUIInstaller.swift tests/GUIUpdaterTests.swift -o target/gui-tests
target/gui-tests
python3 tests/gui_install.py
for test in Configs PrivacyChecks Onboarding; do
  xcrun swiftc -swift-version 5 -parse-as-library -warnings-as-errors macos/IconSelection.swift macos/OnboardingTools.swift macos/Privacy.swift "tests/$test.swift" -o "target/$test"
  "target/$test" "$PREVIOUS"
done
bash macos/dmg.sh --adhoc
version=$(plutil -extract CFBundleShortVersionString raw macos/Info.plist)
python3 tests/release.py "dist/Kanata-GUI-$version-arm64-adhoc.dmg" "$PREVIOUS"
```

The last test verifies the image and its sidecar, mounts read-only, checks the Applications link, validates original bundle seals and exercises old → new → old → new with a disposable home. To keep cfprefsd away from real preferences it changes the ID and re-signs **only temporary copies** before launching them. It checks selection, notes and source bytes, not Gatekeeper, real grants or hardware. Also run the [native fixtures](docs/development.md#native-fixtures) and [hardware checks](docs/development.md#hardware-acceptance). Reject a changed or truncated image. Do not distribute `-local` builds.

## Public release checks

- Review a clean source commit, license and attribution, dependency and privileged installation changes. Check that the Cargo and bundle versions agree and the build number increases. Keep release notes explicit about compatible controller, driver and engine versions. Do not introduce a preference migration an older build cannot read without a tested recovery path.
- Include `LICENSE` and required third-party notices in the app’s `Contents/Resources` before signing.
- For `-adhoc.dmg`, verify both signatures are ad hoc, explicitly label the release as **not notarized** and link to [Apple’s per-app approval instructions](https://support.apple.com/en-us/102445). Gatekeeper rejection is expected. Never advise disabling security tools. Record the exact checksum and any untested platforms or manual steps in the release notes.
- Inspect the mounted image for stray files, local paths and incorrect architectures. Check the embedded controller digest, minimum macOS and version. Refresh third-party notices when dependencies change.
- Publish only after explicit approval. Verify the tag, stable status and asset checksums with an anonymous download. Retain all previous releases. The first public version has no earlier public rollback image.

## Additional requirements for future notarized releases

- Build with Developer ID Application, hardened runtime and secure timestamps. Sign the controller before embedding its digest. Check the Team ID, signatures and controller hash again. Sign the DMG; submit to Apple with `notarytool` using a Keychain profile, wait for acceptance, staple and validate. Use [Apple’s distribution guide](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution). No credentials in the repository.
- Name the final image `Kanata-GUI-<version>-arm64.dmg`. Compute `shasum -a 256` from the image directory **after** stapling, with a relative basename in the `.sha256` sidecar. Repeat `tests/release.py` on those exact files. Check `spctl --assess --type execute --verbose=4` on the untouched installed app. A checksum alone does not authenticate a download.
- Test actual browser-downloaded, quarantined artifacts on clean supported macOS accounts, including the minimum OS. Confirm normal opening, no duplicate launcher, service setup, login, consent, pause/resume, config switching, quit and a real keyboard. Upgrade, roll back and upgrade again without edits to the keymaps. If a release changes privileged components, verify those transitions separately. Stop on failure.
