# Troubleshooting

## Typing stopped or the mapping is wrong

1. Use the mouse to choose **Pause** from the menu bar. Confirm Kanata stopped before reconnecting devices or editing permissions. Quitting the GUI alone normally leaves the engine running.
2. For a bad mapping, fix the [selected file](configuration.md) or switch to a trusted one. For a permission error, restore **both Input Monitoring and Accessibility** (also called Device Control and Data Access) for `/Library/KanataGUI/kanata`. The manager’s optional Accessibility permission is separate.
3. Choose **Check**, then **Resume** once to start a fresh process. Test a known mapping and verify Pause returns normal typing.

## Kanata will not start or restart

- In **General → Kanata Components**, check **Driver extension** and **Driver helper** separately. Use **Extensions…** to approve the extension in Login Items & Extensions, then **Refresh**. Approval alone does not mean the helper is running.
- If installation was interrupted, read the error and check the installed versions on the engine and driver rows before retrying. Use **Set Up Helper…** if offered for a missing controller. Never delete shared driver folders by hand.
- If **Check** fails, verify the selected path, includes and [engine variant](updates.md). If it succeeds, still check permissions and device filters. A receiver or mouse can expose keyboard interfaces; excluding its name also excludes those keyboard buttons.
- If recovery stopped after quitting or logging in, check [startup and watch settings](recovery.md). A safety pause needs manual attention.

## Change permissions safely

Kanata can hold keyboard interfaces exclusively even after losing permission. Choose **Pause to Edit** before using **Grant Permission…** for either engine row. The GUI cannot prevent changes made directly in System Settings. Do not revoke live grants to test the safeguard.

The two Kanata rows target `/Library/KanataGUI/kanata`; Accessibility also runs its verified `--macos-request-permissions` action in a temporary login-session job. Pause before editing engine permissions. The optional Kanata GUI row targets the installed GUI. Only macOS can grant access. The three rows explain each permission without persistent status badges. Opening General does not open System Settings. Only an explicit grant action opens a privacy pane.

During that action the GUI can check its own Accessibility trust directly or inspect the visible Settings pane for the engine if trusted. A matching grant closes the guide and briefly confirms success. An exact disabled engine switch can be shown in the guide; hidden or ambiguous entries do not imply denial. Dated observations in `privacy.json` are not displayed as current grants. Startup errors and safety pauses remain actionable. The draggable guide follows the System Settings window on the right or left when space allows. Otherwise it stays floating. It closes automatically only on a positive observation for its target. Duplicate rows or mismatched file URLs cannot confirm a grant. macOS may not expose paths or signing identities, so one same-named row alone cannot verify a specific build. No switch is changed. A switch reading is not proof of actual event delivery.

## Why did Kanata pause?

While the GUI and engine run, a narrowly filtered local `log stream` watches for new macOS `tccd` denials and deletions for the two permissions of the exact engine path. It never reads past records to trigger a pause. A freshly inspected off switch with a matching file URL can also trigger the safeguard. Missing or ambiguous rows, a name alone, and changes to the GUI’s own grant do not pause the engine. No automatic prompt, focus change or auto-resume follows a safety pause. The reason appears in Settings and the menu. Only a successful manual start clears it.

This is best effort. macOS can redact, omit or change log events, Settings may not expose paths, and the GUI must be open with a working controller. Do not test by revoking live grants.

## Logs

Logs shows launchd job status, exit codes, up to 200 session events (UTC), and errors. Refresh updates the service snapshot. A failed launch may include recent macOS permission decisions when available. Only the matching engine’s permission status is kept, not raw OS messages. Use Copy Logs only after reviewing for private paths and config excerpts.

New installs direct error-only Kanata output to `/Library/KanataGUI/engine.log` with a read ACL for the installing account. The UI shows the latest 24 KiB / 100 lines; the disk file is not rotated automatically. For an earlier install, pause first and use **Logs → Enable Engine Errors…**. This optional one-time administrator action changes only the engine LaunchDaemon and its output file. It does not reinstall the driver, start remapping or recover old output. Normal control still requires no administrator dialog. Offboarding removes the managed log.

## Remove the managed installation

Use **Offboarding → Remove Components…** only for removal, not an update. It removes managed jobs, engine, controller, log, standalone driver files tracked by the receipt and settings. macOS may request deactivation. Verify the login item is gone; if removal fails, turn it off in System Settings. The GUI bundle, original configs and macOS privacy records remain.

[Documentation index](README.md)
