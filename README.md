# kanata-gui

Kanata GUI supervises the [Kanata](https://github.com/jtroo/kanata) keyboard remapper from the macOS menu bar. If your shortcuts stop working after sleep or a keyboard reconnect, you shouldn’t have to restart Kanata by hand.

- **Automatic recovery:** By default, the app restarts Kanata on wake or when it detects a keyboard change. If Kanata stopped unexpectedly, those events can start it again. A pause blocks recovery.
- **After a Mac restart:** You can [resume remapping at login](docs/recovery.md#after-a-mac-restart) by enabling both startup options. Kanata doesn’t start at boot.

Keep the app in the menu bar for recovery. You can close Settings. **To stop remapping, choose Pause, not Quit.**

<p>
  <a href="docs/images/kanata-general.png"><img src="docs/images/kanata-general.png" width="49%" align="top" alt="General settings with ~/.config/kanata/kanata.kbd selected and validated"></a>
  <a href="docs/images/kanata-devices.png"><img src="docs/images/kanata-devices.png" width="49%" align="top" alt="Devices settings with the built-in keyboard selected and a USB keyboard excluded"></a>
</p>

*Example setup: choose a `.kbd` file in General, then select which keyboards to remap in Devices. Click either screenshot to enlarge it.*

## Install

You’ll need an Apple Silicon Mac running macOS 14 or later, administrator approval and a trusted Kanata `.kbd` file. Don’t install alongside another Kanata manager or a shared Karabiner setup.

1. [Download the latest DMG](https://github.com/plasmadice/kanata-gui/releases/latest) and its `.sha256` file into the same folder.
2. In Terminal, run `shasum -a 256 -c Kanata-GUI-0.4.0-arm64-adhoc.dmg.sha256` from that folder, substituting the downloaded version. Continue only if it prints `OK`.
3. Open the DMG, drag **Kanata GUI** to **Applications**, eject the image and open the installed app.

The app is ad-hoc signed, not notarized. The checksum verifies the download, not the publisher. For an unidentified developer warning, use [Apple’s Open Anyway instructions](https://support.apple.com/en-us/102445) only if you trust the source. **Stop on damage or malware warnings.** Never disable Gatekeeper.

## Start remapping

1. Open **Settings** from the menu bar. In **General** (called **Onboarding** in 0.4.0), choose **Kanata Components → Install…**. Approve setup and the Karabiner driver extension.
2. Grant **Input Monitoring** and **Accessibility** to `/Library/KanataGUI/kanata`. Accessibility for the GUI is optional. Always **Pause** before changing Kanata’s permissions.
3. Choose **Add Configs…**, select your `.kbd` file and confirm the selected path. Kanata runs with elevated privileges. Use only configs and included files you trust.
4. Choose **Check**. If it passes, choose **Resume** and test a familiar remap. If typing goes wrong, use the mouse to choose **Pause**.

## Help

[Recovery and startup](docs/recovery.md) · [Troubleshooting](docs/troubleshooting.md) · [Configuration and devices](docs/configuration.md) · [Updates and rollback](docs/updates.md) · [Development](docs/development.md) · [All guides](docs/README.md)

Kanata GUI uses the [MIT License](LICENSE). Kanata and the Karabiner driver have their own licenses.
