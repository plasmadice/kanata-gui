# Development

Run from the repository root on Apple Silicon with macOS 14+, Xcode tools and Rust 1.88+. Use a disposable checkout and test account. Python 3 is for test scripts, not the installed app.

## Build a local disk image

```sh
cargo test --locked
bash macos/dmg.sh
version=$(plutil -extract CFBundleShortVersionString raw macos/Info.plist)
(cd dist && shasum -a 256 -c "Kanata-GUI-$version-arm64-local.dmg.sha256")
```

The local package script uses a fresh staging directory and refuses to overwrite an existing image. For a bundle only, use `OUT_DIR=target/dev bash macos/build.sh` with a fresh output directory. See [release checks](../RELEASING.md). Default signing is ad hoc. Set `SIGN_IDENTITY` to a suitable local signing identity to sign builds consistently. Pick a stable app location before enabling the login item or granting the optional manager Accessibility permission. Rebuilding an ad-hoc app may require renewed consent.

The build signs the small control executable first and embeds its SHA-256 in the Rust library. Do not re-sign the helper separately. Avoid Cargo `strip = true` here: stripping host proc macros can make dyld reject their LINKEDIT layout.

## Check the artwork

`macos/DrawIcons.swift` draws the four keycaps from paths inspired by the [Kanata simulator favicon](https://jtroo.github.io/). The build creates standard and Retina icon sets and bundles them before signing. For a bundle built with the `OUT_DIR` above, generate `target/Kanata-Icons.png` and check the artwork and preference combinations:

```sh
xcrun swift tests/Preview.swift 'target/dev/Kanata GUI.app'
xcrun swiftc -parse-as-library macos/IconSelection.swift tests/Icons.swift -o target/icon-tests
target/icon-tests 'target/dev/Kanata GUI.app/Contents/Resources'
```

## Service and UI tests

Follow the [local qualification commands](../RELEASING.md#local-qualification) for the Rust core, controller, Swift panels and updater. `tests/control.py` uses a unique GUI launchd job running `/bin/sleep`. `tests/permission_pause.py` requires a configured test Mac and uses a disposable job and separate profile for pause, quit and relaunch. Never revoke live grants. `tests/update.py` tests replacement and rollback without elevation. Panel tests do not establish actual permissions.

## Native fixtures

Prepare `target/fixture/` from the official assets in [the catalog](../releases.json). Verify each digest before running anything. Use separate copies, not links:

- `engine.zip` and `driver.pkg` from the first compatible catalog pair, plus its executable Standard `kanata`.
- Every catalog arm64 archive as `<archive-sha256>.zip`.
- The first five driver packages and 6.2.0 as `<package-sha256>.pkg`.

```sh
cargo test --locked --lib -- --ignored --nocapture --test-threads=1
python3 tests/update_flow.py
```

The ignored tests check includes, device names, checksums, generated plists, staging and script syntax without installation. `native_fixture` needs a visible keyboard. The update flow uses the real Swift/Rust bridge with simulated device state, network, alerts and final installation.

## Hardware acceptance

Use a separate disposable Mac for installation and removal. For hardware acceptance, test a simple disposable mapping, confirm Pause restores native input and Resume restores the mapping without an administrator prompt. Exclude and allow the external keyboard, unplug/reconnect it, repeat while paused, and check sleep/wake. Then verify offboarding and that the original file and includes remain unchanged. Unit tests and a running process alone do not establish those results.

[Documentation index](README.md)
