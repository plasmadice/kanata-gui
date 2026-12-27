# Automatic recovery and service controls

Keep Kanata GUI running in the menu bar. Closing Settings is fine. If a keyboard reconnects or your Mac wakes, the GUI can restart Kanata to pick up the available keyboards. Restarting briefly releases them.

**Need normal typing back now?** Click the menu-bar icon with the mouse and choose **Pause**, not Quit. [Recover input safely](troubleshooting.md).

## What triggers a restart?

In **General → Auto restart**, choose which changes the GUI should watch:

- **Watch for keyboard changes** (on by default). The GUI compares keyboard registry IDs, not just names. A changed set after the first sample, or a wake notification even with the same devices, triggers a restart for a running engine. If Kanata stopped unexpectedly but the GUI still expects it to run, the same events can start it again.
- **Reload config when the file changes** (off by default). With Standard, a detected edit restarts a running engine only after validation. The GUI tracks the main file’s contents and the file identity and modification time of resolved top-level includes. This is not a recursive backup. [Command-enabled profiles](updates.md#command-enabled-profiles) require new approval for changes.
- **Check every** sets both polling intervals. The default is 5 seconds; choose 5, 10, 15, 30, 45 or 60 seconds. Older custom values within that range remain until changed; shorter ones become 5 seconds. Changes between samples can be missed. Wake triggers a scan without waiting for the interval.

A pause blocks these restarts. Before starting, the GUI checks the controller, driver extension and helper, component compatibility and profile. It checks service status again after startup. If the engine exits unexpectedly, the GUI can report the stop; **it does not retry every poll**. Check [Logs and startup errors](troubleshooting.md) and use **Resume** after fixing the cause. Running status alone cannot confirm a physical remap.

## After a Mac restart

The engine does not start at boot. To resume after signing in, first test your mapping, then enable both switches in **General → Startup**:

1. **Open Kanata GUI at login** launches the manager. Approve it in Login Items if requested.
2. **Auto start Kanata when this app opens** asks the manager to start a stopped engine on launch. This is off by default. It requires a selected config and no active pause.

A manual pause survives wake and relaunch. Turning auto start on clears a manual pause for future launches, but not a permission safety pause. After permission loss, restore both grants and successfully resume manually.

## Closing Settings versus quitting

Closing Settings removes the window from the Dock and app switcher, not the menu-bar manager. Quitting ends watching, permission monitoring and automatic reload.

Quitting leaves Kanata running by default. Enable **General → Startup → Stop Kanata when this app quits** to have Quit (including ⌘Q) ask before stopping remapping. Choose **Don’t warn me again** when confirming, or change **Warn before stopping Kanata on quit** in General. If the controller cannot confirm the stop, the GUI stays open. A normal stop on quit does not disable the next auto start. Force Quit and crashes bypass normal termination.

## How the service works

The GUI runs as your login user. The system jobs under `dev.kanata-gui.` have different roles:

- `control` and `vhid`: launchd starts and keeps the privileged controller and virtual keyboard daemon running.
- `activate`: one-shot driver activation.
- `engine`: Kanata itself, with both `RunAtLoad` and `KeepAlive` off. The controller starts or restarts this job on request. Pause sends `SIGTERM` instead of suspending a process that owns the keyboard.

The controller under `/Library/KanataGUI` checks the local socket peer’s user ID. It trusts the installing account, not just this app. Its only operations are status, start, pause and restart for the engine. There is no remote listener, saved password, sudoers rule or arbitrary command interface. Changing or removing system components requires fresh administrator approval.

See the [restart policy](../src/lib.rs), [device monitor](../src/watch.rs), [job definitions](../src/install.rs) and [controller](../src/bin/kg-control.rs).

[Documentation index](README.md)
