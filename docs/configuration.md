# Configuration and devices

## Switch configurations

Use only trusted files and includes: **the engine runs with elevated privileges**. A saved selection takes precedence even if missing. Restore it or explicitly choose another file. Without a selection, the GUI suggests the first file found in this order without starting remapping:

1. `$XDG_CONFIG_HOME/kanata/kanata.kbd` if configured
2. `~/.config/kanata/kanata.kbd`
3. `~/Library/Application Support/kanata/kanata.kbd`
4. `~/kanata.kbd`

In **General → Your Config**:

1. Choose **Add Configs…** for one or more files. The first becomes selected if none was selected. Check the path in the header to distinguish identical names.
2. **Pause**, then choose **Use** to switch. This clears temporary device overrides but preserves file exclusions. Selection does not establish validity.
3. Choose **Check**, resolve any errors, then **Resume**. For `cmd_allowed`, [review changes first](updates.md#command-enabled-profiles).

Use **Edit Description…** for notes. **Remove from List** forgets an inactive path without deleting it. **Open Config** tries the `.kbd` file association, the default text editor, then TextEdit.

## What changes on disk?

`~/Library/Application Support/Kanata GUI` holds settings, verified caches and the Standard runtime copy. Before starting, the engine checks the original and the candidate with `--check`. The GUI applies overrides and resolves relative top-level includes against the source directory in the copy. Failed validation prevents replacement of `runtime.kbd`. Includes remain external files, not snapshots.

## Choose keyboards

**Devices** runs the verified engine’s `--list` directly; no `PATH` changes are needed. The detailed list keeps duplicate interfaces, hashes, vendor and product IDs, and virtual rows. **Selected** means allowed by the configuration and overrides, not proof that Kanata grabbed a keyboard.

Switches group devices by product name, including keyboard endpoints exposed by mice or receivers. Identical names share a switch, even though the watcher tracks registry IDs separately. Switches override literal top-level macOS name filters, not arbitrary hashes or dynamic expressions. Keep complex filters in the source; the list may not reflect filters in other files. Choose **Use Devices from Config** to clear overrides.

## Save or undo exclusions

With Standard, toggling a device validates a runtime override and restarts a running engine without editing the original. **Save Exclusions to Config…** is a separate confirmation. It is offered only for supported literal `macos-dev-names-exclude` lists in an eligible user-owned regular file. Existing quoted 0x hashes are preserved. Devices with matching hash exclusions are read-only, and dynamic or indirect filters can prevent saving.

The app checks the reviewed file and choices for changes, validates a staged edit with Kanata, swaps files atomically on supported filesystems and verifies the original at `<filename>.kanata-gui-<timestamp>.bak`. To revert, pause remapping, restore the backup with your editor and check the config before resuming. No other platform’s list is rewritten.

## Icons

At the bottom of **General**, pick **App icon** and **Dock icon** separately. Both default to Sakura. Previous Menu bar and Dock choices migrate independently. The App selection updates the menu bar. Finder and launchers use the bundled Sakura icon. The signed manager bundle remains untouched. Running uses the original keycap; stopped adds a pause badge on the menu bar and Dock. Offboarding clears both preferences.

[Documentation index](README.md)
