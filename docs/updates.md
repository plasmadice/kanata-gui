# Components and updates

## Choose compatible components

Do not install alongside another manager or a shared Karabiner setup. In **General → Kanata Components**, choose **Install…** for a fresh Standard installation. Setup verifies pinned downloads and asks for administrator approval. It does not start remapping. [Check the extension and permissions](troubleshooting.md) before resuming.

**General → Kanata Components** lets you pick either Kanata or the standalone DriverKit release first. The GUI keeps a compatible partner or selects the first matching release in [releases.json](../releases.json). Changing the release, binary or driver previews the complete compatible selection. Cancel leaves the preferences and remapping unchanged. Confirming pauses remapping first and keeps it paused until Resume. If setup is needed, the app downloads and verifies missing files and requests administrator approval. The command variant still needs separate profile review. If setup fails or approval is canceled after pausing, check the Installed labels before resuming.

New installations recommend stable Kanata 1.13.0 with driver 9.1.0 (protocol 7). The [tagged macOS guide](https://github.com/jtroo/kanata/blob/v1.13.0/docs/setup-macos.md) requires the newer driver protocol, not the legacy 6.2.0 pairing. Saved choices are preserved. The five most recent releases in each list are in publication order, including previews. A selected older compatible driver is shown separately. Preview tag 1.13.0-prerelease-1 reports 1.13.0-prerelease-2. The catalog is pinned at build time. Sources: [Kanata](https://github.com/jtroo/kanata/releases) and [VirtualHIDDevice](https://github.com/pqrs-org/Karabiner-DriverKit-VirtualHIDDevice/releases).

## Settings → General → Updates

At the bottom of General, each component has its own **Automatically check for updates** checkbox. **Check for Updates** checks that row. **Check for All Updates** checks all three, even rows with automatic checks turned off. These checks do not install anything. If one check fails, the other results are still available.

The menu bar’s **Check for updates** checks only rows with automatic checks turned on. It opens General → Updates and shows progress and results for those rows, including any errors. With all three off, it makes no update requests. Use **Check for All Updates** in Settings to override the switches. Neither action downloads or installs an update.

For menu integration, call `Agent.checkEnabledUpdates()` on the main actor (no arguments or return value). It reads `updates.guiAutomatic`, `state.kanataUpdate.enabled` and `updates.driverAutomatic` at invocation, then returns without waiting for network results. `UpdateCoordinator.checkEnabled(_:engine:)` shares in-flight checks with Settings and publishes results for the live summary. No extra timer, notification permission or installation callback is needed.

## Virtual keyboard driver checks

The package version comes from `pkgutil --pkg-info org.pqrs.Karabiner-DriverKit-VirtualHIDDevice`, not the selected version or the extension version. The [9.1.0 metadata](https://github.com/pqrs-org/Karabiner-DriverKit-VirtualHIDDevice/blob/v9.1.0/version.json) lists extension 1.8.0 and client protocol 7. A check only reads the official GitHub releases and local status. It offers the newest stable package matching the installed engine protocol **and** the embedded catalog, never an unreviewed download. Protocol 5 stays on 6.2.0. For unlisted versions, update Kanata GUI; for missing receipts, mismatched selections or unavailable helpers, inspect Kanata Components before proceeding. Do not overwrite a shared installation.

In **Updates → Virtual keyboard driver**, choose **Update Driver…** to review the compatible version. This runs normal setup, including reinstalling the same engine variant and packaged helper. Cancel before applying leaves selections and input untouched. Confirmation rechecks the offer, pauses remapping and saves the selection. Continue through Standard install or separate command profile review. If setup fails or authorization is cancelled, remain paused, inspect the receipt and selected versions and retry setup or reselect the installed pair.

Verification on Apple Silicon: run `cargo test --locked --lib driver` and `cargo test --locked --lib official_feed -- --ignored` (network required). For native asset fixtures, `target/fixture/driver.pkg` must be the first catalog driver, also copied as `<sha>.pkg`. Run `python3 tests/permission_pause.py` on a configured test Mac. On a separately authorized test installation, verify the package SHA-256, `pkgutil --check-signature` (Developer ID Installer team G43BCU2T37) and `spctl -a -t install -vv`. Test cancellation and successful administrator authorization separately. Check the new receipt, unchanged engine version/variant, `systemextensionsctl list` for the enabled vendor extension and `launchctl print system/dev.kanata-gui.vhid` for the running helper. Approve Driver Extensions in System Settings if asked; restart only when requested by macOS. Check privacy grants and deliberately Resume to verify a physical remap and Stop to verify release. A receipt alone does not prove working input.

## Local files

**General → Kanata Components** → **Kanata binary** controls the installed executable, not just validation. Standard is the default. The confirmation shows every matched component, including any automatic release or driver changes. **Load local file…** ends each release menu. After the experimental-use warning, select a regular Apple Silicon engine or an official release ZIP from the Kanata menu, or a driver `.pkg` from the driver menu (up to 64 MiB). A catalog match caches the verified file and offers the same confirmation before switching. Raw executables select their own variant; ZIPs keep the existing variant. Unlisted files receive static checks only. Never use drivers from untrusted sources.

## Command-enabled profiles

**cmd_allowed** is optional. With [danger-enable-cmd yes](https://github.com/jtroo/kanata/blob/v1.13.0-prerelease-1/docs/config.adoc#danger-enable-cmd), commands in this profile can run **as root**. Do not approve writable scripts, command paths, or untrusted inputs. The app never edits your config to enable commands. Pause and choose **Review & Install…** to inspect the rendered profile, authorize installation, then check permissions and Resume. Only self-contained configurations are supported in this mode. A conservative include guard may also reject mentions in comments.

After pausing, setup verifies the selected binary and the reviewed profile hash before replacing services. The command-enabled job uses a root-owned `approved.kbd` instead of the mutable runtime file. Automatic file reload is disabled for this variant. Config or device changes require **Review Profile…** and approval; unchanged pause/resume does not. Switching back to Standard removes the protected copy. Check engine permissions after changing binaries.

## Check for Kanata updates

Automatic checks for **Kanata engine** are on by default. Turning them off stops background engine checks and dismisses alerts, but you can still check manually and act on the result in Settings. Existing engine preferences are preserved. Automatic GUI and driver checks default to off so upgrading does not add network requests.

For a verified Kanata installation, the GUI checks [official Kanata releases](https://github.com/jtroo/kanata/releases) in the background at launch and every six hours, retrying after 15 minutes on failure. It compares the installed release tag, not the picker selection, with the highest stable version. The check sends no config or installed version to GitHub. Discovery does not install anything or change the pinned catalog.

Use **Check for Updates** under **Kanata engine** to check now. With automatic checks enabled, a newer stable release adds **Update...** to both the app menu and the menu bar icon’s menu. The icon also shows a red dot, and the Dock shows a badge. Selecting the notification or either menu item opens **General → Updates → Kanata engine**. **Ignore This Version** hides that offer across launches. Expand **Ignored Versions** and choose **Reset Ignored Versions** to restore offers without repeating an already delivered alert.

If a check finds newer prereleases, **Prereleases** lists links to their GitHub release notes, even when there’s no stable update. Opening a link doesn’t select, download or install a version. Prereleases never trigger update alerts.

## Test and install an engine update

In **General → Updates → Kanata engine**, open **Changelog**, choose **Download**, then **Test Config**. Downloading never starts installation.

Download verifies the official Apple Silicon ZIP against the embedded SHA-256 and any GitHub digest, then checks the selected executable’s hash and version. Releases without catalog pins require a newer Kanata GUI. Test Config uses the staged engine’s `--check` as the current user on the selected file and a temporary runtime copy with device overrides. It does not start a second remapper. The result is separate from the installed engine’s status. Neither step changes the driver, active engine, runtime config or selection.

Installing is a separate confirmation for an existing managed installation. Keep the installed variant selected. For cmd_allowed, pause and review the unchanged approved profile; approve any edits in Kanata Components first. Installation checks the selected config again, prepares both driver packages if a protocol change is needed, pauses remapping and asks for administrator approval.

The update keeps the existing jobs and helper, replaces the engine by same-volume rename and attempts to restore the previous engine on installation failure. If driver installation has started, recovery also attempts to reinstall the verified prior package. macOS can require renewed driver or privacy approval. If rollback fails, keep the staging directory named in the error. Check Kanata Components before resuming, especially if recovery reports an error.

## Update or roll back the GUI

In **Settings → General → Updates → Kanata GUI**, choose **Check for Updates**. If a newer stable version is available, choose **Download and Install…** and confirm. Cancel leaves the offer in place. You can close Settings and return while the app updates. Choose **Relaunch Kanata GUI** when ready; normal stop-on-quit preferences apply. Keep the previous app shown there until the update works. Use **Check for Updates** again after a failure. See [verification and recovery](gui-updater.md) for installation requirements and macOS approval details.

For manual installation or rollback, use **All Versions** to get a stable DMG from [GitHub Releases](https://github.com/plasmadice/kanata-gui/releases). Keep the last working DMG. Quit the GUI, replace the existing app in Applications with the newer or older version, then reopen it. Don't offboard: that removes managed components and preferences. Switching GUI versions doesn't install or downgrade Kanata or a driver. Older single-config versions see only the selected file. Updating again restores the saved list. Consult release notes for compatibility before rolling back. Version 0.4.0 is the first public release; there is no earlier public DMG.

Migrating from a development checkout? Quit first. Retire only your old forwarding app in `~/Applications` (bundle ID `dev.kanata-gui.launcher`) and keep the previous manager outside search paths for recovery. Verify your login item and optional GUI Accessibility grant after moving. Never remove an unrelated application just because its display name matches.

[Documentation index](README.md)
