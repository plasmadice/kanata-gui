"""Run python3 tests/update_flow.py on arm64 macOS with the pinned target/fixture/engine.zip.
Uses a private copy and real Swift/Rust bridge. Fake device state, HTTP, alerts and final install only."""
from pathlib import Path
from tempfile import TemporaryDirectory
import hashlib, json, os, shutil, subprocess, uuid

base = Path(__file__).resolve().parents[1]
if not __debug__ or not os.getuid():
    raise SystemExit('Run as an unprivileged user with assertions enabled.')
engine = json.loads((base / 'releases.json').read_text())['engines'][0]
archive = base / 'target/fixture/engine.zip'
assert engine['tag'] == '1.13.0' and hashlib.sha256(archive.read_bytes()).hexdigest() == engine['archive']

def release(tag, preview):
    asset = 'macos-binaries-arm64.zip'
    return dict(tag_name=tag, draft=False, prerelease=preview, assets=[dict(
        name=asset, size=archive.stat().st_size, digest='sha256:' + engine['archive'],
        browser_download_url=f'https://github.com/jtroo/kanata/releases/download/{tag}/{asset}')])

stable = release('v1.13.0', False)
preview = release('v1.14.0-rc.1', True)

def edit(file, start, end, replacement):
    p = Path(file)
    text = p.read_text()
    assert text.count(start) == 1, start
    i = text.index(start)
    j = text.index(end, i + len(start)) if end else i + len(start)
    p.write_text(text[:i] + replacement + text[j:])

with TemporaryDirectory(dir=base) as tmp:
    os.chdir(tmp)
    for name in ['macos', 'src']:
        shutil.copytree(base / name, name)
    for name in ['Cargo.toml', 'Cargo.lock', 'releases.json']:
        shutil.copy(base / name, name)
    shutil.copy(archive, 'engine.zip')
    for name, feed in dict(current=[], stable=[stable], preview=[preview], mixed=[preview, stable],
                           late=[stable] * 100).items():
        Path(name).write_text(json.dumps(feed))
    Path('failed').write_text('not JSON')
    def driver_release(driver):
        tag = 'v' + driver['version']
        pkg = 'Karabiner-DriverKit-VirtualHIDDevice-' + driver['version'] + '.pkg'
        url = f'https://github.com/pqrs-org/Karabiner-DriverKit-VirtualHIDDevice/releases/download/{tag}/{pkg}'
        return dict(tag_name=tag, draft=False, prerelease=False, assets=[dict(
            name=pkg, state='uploaded', digest='sha256:' + driver['sha'], browser_download_url=url)])
    Path('compatible').write_text(json.dumps([driver_release(d) for d in json.loads(Path('releases.json').read_text())['drivers']
                                              if d['version'] in ('6.2.0', '9.1.0')]))
    Path('transport').write_text('''#!/bin/sh
set -eu
for url do :; done
case "$url" in
    https://api.github.com/repos/pqrs-org/Karabiner-DriverKit-VirtualHIDDevice/releases*)
        echo driver >> driverRequests
        test -f online && cat compatible || exit 1;;
    https://api.github.com/repos/jtroo/kanata/releases*)
        printf '%s\\n' "$url" >> requests
        feed=$(cat feed)
        if test "$feed" = late; then
            touch started
            n=0; while ! test -f resume; do n=$((n+1)); test "$n" -lt 500; sleep 0.02; done
        fi
        cat "$feed"
        if test "$feed" = late; then touch finished; fi;;
    https://github.com/jtroo/kanata/releases/download/v1.13.0/macos-binaries-arm64.zip)
        touch downloaded; cat engine.zip;;
    *) exit 1;;
esac
''')
    Path('transport').chmod(0o700)
    for f in ['src/updates.rs', 'src/install.rs', 'src/driver_updates.rs']:
        edit(f, '"/usr/bin/curl"', None, '"./transport"')
    lib = 'src/lib.rs'
    edit(lib, 'fn privacy(action:', 'fn bit(', 'fn privacy(_: &str) -> i32 { 0 }\n')
    edit(lib, '    fn poll_status(&mut self, force:', '    fn observe(', '''    fn poll_status(&mut self, _: bool, _: bool) {
        self.helper = true;
        self.installed_engine = self.p.engine.clone();
        self.installed_driver = self.p.driver.clone();
    }
''')
    edit(lib, '    fn poll_scan(&mut self, wake:', '    fn detect(', '    fn poll_scan(&mut self, _:bool, _:bool, _:bool) -> Result<()> { Ok(()) }\n')
    edit(lib, '        let Some(home) =', '            Err(e) => {', '''        match Manager::load(PathBuf::from("private")) {
            Ok(m) => *guard = Some(m),
''')
    edit(lib, '        m.dispatch(&req.action, &req.value)?;', None, '''        match req.action.as_str() {
            "tick" | "wake" | "onboarding" | "checkKanataUpdate" | "checkDriverUpdate" | "planDriverUpdate" | "updateChecks" | "downloadKanata" => m.dispatch(&req.action, &req.value)?,
            "installKanata" => fs::write("confirmed", &req.value)?,
            _ => panic!("unexpected action"),
        }''')
    Path('private').mkdir()
    Path('private/settings.json').write_text(json.dumps(dict(engine='1.12.0', driver='6.2.0')))
    app = 'macos/App.swift'
    edit(app, 'let guiUpdater = GUIUpdater()', None,
         'let guiUpdater = GUIUpdater(installed: "0.9.9", lookup: { _ in nil })')
    # Drive presentation-only phases without downloading, replacing or launching an app.
    edit('macos/GUIUpdater.swift', 'private(set) var phase:', None, 'var phase:')
    edit(app, '@main @MainActor', None, '@MainActor')
    edit(app, '    private lazy var item =', '\n', '    private let item = MenuSink()')
    edit(app, '    private let notificationCenter =', '\n', '    private let notificationCenter: Alerts? = Alerts()')
    edit(app, '        NSWorkspace.shared.notificationCenter.addObserver', '        applyIcons()', '')
    edit(app, '    @objc private func showSettings() {', '\n    }', '    @objc private func showSettings() {')
    with Path(app).open('a') as f:
        f.write(r'''
import Vision
private final class MenuSink { var button: NSButton?; var menu: NSMenu? }
@MainActor private final class Alerts {
    weak var delegate: UNUserNotificationCenterDelegate?
    var prompts = 0
    var titles: [String] = []
    func requestAuthorization(options: UNAuthorizationOptions) async throws -> Bool { prompts += 1; return true }
    func add(_ request: UNNotificationRequest) async throws {
        precondition(request.identifier == UpdatePreferences.notificationID)
        titles.append(request.content.title)
        try request.content.title.write(toFile: "delivered", atomically: true, encoding: .utf8)
    }
    func removePendingNotificationRequests(withIdentifiers ids: [String]) { precondition(ids == [UpdatePreferences.notificationID]) }
    func removeDeliveredNotifications(withIdentifiers ids: [String]) {
        precondition(ids == [UpdatePreferences.notificationID])
        try? FileManager.default.removeItem(atPath: "delivered")
    }
}
private extension Agent {
    func probe(_ phase: String, _ suite: String) throws {
        let store = UserDefaults(suiteName: suite)!
        updates = UpdatePreferences(store)
        let alerts = notificationCenter!
        func exists(_ name: String) -> Bool { FileManager.default.fileExists(atPath: name) }
        func write(_ file: String, _ value: String) { try! value.write(toFile: file, atomically: true, encoding: .utf8) }
        func count() -> Int { ((try? String(contentsOfFile: "requests", encoding: .utf8)) ?? "").split(separator: "\n").count }
        func wait(_ condition: () -> Bool) {
            let limit = Date(timeIntervalSinceNow: 6)
            while !condition() {
                guard limit > Date() else { print("FAIL: timeout", phase, failure, state?.kanataUpdate.status ?? "nil"); exit(1) }
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
            }
        }
        func drain() { wait { pending == 0 }; precondition(failure.isEmpty, failure) }
        func act(_ key: String, _ value: String = "") { send(key, value); drain() }
        func check(_ status: String, previews: Int = 0) {
            let s = state!, u = s.kanataUpdate
            let offered = status == "available"
            precondition(u.status == status && u.enabled == (status != "disabled"), u.status)
            precondition(u.prereleases.count == previews && u.latest?.version == (offered ? "1.13.0" : nil))
            precondition(s.recommended == "1.13.0" && s.engine == "1.12.0")
            precondition(offeredVersion == u.latest?.version && (NSApp.dockTile.badgeLabel == "1") == offered)
            for menu in [NSApp.mainMenu!.items[0].submenu!, item.menu!] {
                precondition(menu.items.filter { $0.title == "Update..." && !$0.isHidden }.count == (offered ? 1 : 0))
            }
        }
        func settle() {
            wait {
                if state!.kanataUpdate.status != "checking" && coordinator.results[.driver] != .checking { return true }
                act("tick"); return false
            }
        }
        func blocked() {
            let before = count()
            for action in ["tick", "onboarding", "wake", "tick"] { act(action); check("disabled") }
            precondition(count() == before && alerts.titles.isEmpty && alerts.prompts == 0)
        }
        let before = count()
        write("feed", phase == "restart" ? "preview" : phase == "initial" ? "mixed" : "stable")
        applicationDidFinishLaunching(Notification(name: NSApplication.didFinishLaunchingNotification))
        drain(); settle()
        switch phase {
        case "initial":
            check("available", previews: 1); wait { exists("delivered") }
            precondition(alerts.titles == ["Kanata 1.13.0 is available"] && count() == before + 1)
            let host = NSHostingView(rootView: SettingsView(agent: self)
                .environment(\.openURL, OpenURLAction { _ in .discarded }))
            let panel = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 550, height: 440),
                                 styleMask: [.titled], backing: .buffered, defer: false)
            panel.contentView = host
            func descendants(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(descendants) }
            func render() {
                RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.25))
                host.layoutSubtreeIfNeeded()
                host.displayIfNeeded()
            }
            render()
            let tabs = descendants(host).compactMap { $0 as? NSSegmentedControl }.first!
            let labels = (0..<tabs.segmentCount).compactMap { tabs.label(forSegment: $0) }
            guard labels == ["General", "Devices", "Logs", "Offboarding"] else {
                print("FAIL: unexpected Settings tabs", labels); exit(1)
            }
            let form = descendants(host).compactMap { $0 as? NSScrollView }.first!
            let document = form.documentView!
            func verifyGUI(_ strings: String...) throws {
                render()
                document.scrollToVisible(NSRect(x: 0, y: document.bounds.maxY - 1, width: 1, height: 1))
                render()
                let image = host.bitmapImageRepForCachingDisplay(in: host.bounds)!
                host.cacheDisplay(in: host.bounds, to: image)
                let request = VNRecognizeTextRequest()
                try VNImageRequestHandler(cgImage: image.cgImage!).perform([request])
                let text = request.results!.compactMap { $0.topCandidates(1).first?.string }.joined(separator: " ")
                guard strings.allSatisfy({ text.localizedCaseInsensitiveContains($0) }) else {
                    print("FAIL: GUI presentation", strings, text); exit(1)
                }
            }
            precondition(guiUpdater.phase == .idle)
            panel.setContentSize(NSSize(width: 550, height: 1050))
            try verifyGUI("Updates", "0.9.9", "Check for Updates", "Check for All Updates",
                          "Kanata engine", "Virtual keyboard driver", "Automatically check")
            guiUpdater.phase = .checking
            try verifyGUI("Checking for Kanata GUI updates")
            guiUpdater.phase = .idle
            guiUpdater.check()
            render()
            guard guiUpdater.phase == .current else { print("FAIL: GUI check", guiUpdater.phase); exit(1) }
            try verifyGUI("up to date")
            guiUpdater.phase = .available("0.10.0")
            try verifyGUI("0.10.0", "Download and Install")
            for phase in [GUIUpdater.Phase.downloading, .installing] {
                guiUpdater.phase = phase
                try verifyGUI(phase == .downloading ? "Downloading and verifying" : "Installing Kanata GUI")
                precondition(applicationShouldTerminate(NSApp) == .terminateCancel)
                send("installKanata")
                precondition(progress == nil && pending == 0 && !failure.isEmpty)
                dismissMessage()
            }
            guiUpdater.phase = .failed("Offline")
            try verifyGUI("Offline", "Check for Updates")
            guiUpdater.phase = .relaunchRequired("0.10.0")
            try verifyGUI("Installed: 0.10.0", "Relaunch Kanata GUI")
            guiUpdater.phase = .idle
            panel.setContentSize(NSSize(width: 550, height: 440))
            render()
            print("PASS: General GUI versions, check, install offer, operation guards, failure and relaunch")
            document.scrollToVisible(NSRect(x: 0, y: 0, width: 1, height: 1))
            render()
            tab = "Offboarding"
            render()
            showUpdates()
            render(); drain()
            precondition(tab == "Onboarding", "Update menu must open General")
            let scrolls = descendants(host).compactMap { $0 as? NSScrollView }
            precondition(scrolls.contains { $0.contentView.bounds.minY > 0 }, "Update action must scroll to the engine")
            print("PASS: General tab and update navigation in minimum-size Settings")
            store.synchronize()
            print("PASS: legacy startup, mixed feed, only stable alert and menus")
        case "preferences":
            let panel = NSWindow(contentRect: NSRect(x: -12000, y: -12000, width: 550, height: 790),
                                 styleMask: [.borderless], backing: .buffered, defer: false)
            defer { panel.orderOut(nil) }
            func values() -> [Bool] { [updates.guiAutomatic, state!.kanataUpdate.enabled, updates.driverAutomatic] }
            var expected = [true, false, false]
            precondition(values() == expected)
            func descendants(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(descendants) }
            func render() { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.25)) }
            window = panel
            func click(_ label: String, _ row: Int, count: Int) throws {
                let host = NSHostingView(rootView: SettingsView(agent: self)
                    .environment(\.openURL, OpenURLAction { _ in .discarded }))
                panel.contentView = host
                panel.orderFrontRegardless()
                render()
                let doc = descendants(host).compactMap { $0 as? NSScrollView }.first!.documentView!
                doc.scrollToVisible(NSRect(x: 0, y: doc.bounds.maxY - 1, width: 1, height: 1))
                render()
                let image = host.bitmapImageRepForCachingDisplay(in: host.bounds)!
                host.cacheDisplay(in: host.bounds, to: image)
                let request = VNRecognizeTextRequest()
                try VNImageRequestHandler(cgImage: image.cgImage!).perform([request])
                let labels = request.results!.filter {
                    $0.topCandidates(1).first!.string.localizedCaseInsensitiveContains(label)
                }.sorted { $0.boundingBox.midY > $1.boundingBox.midY }
                precondition(labels.count == count, label)
                let box = labels[row].boundingBox
                let point = NSPoint(x: box.midX * host.bounds.width, y: box.midY * host.bounds.height)
                for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                    NSApp.sendEvent(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [],
                        timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: panel.windowNumber,
                        context: nil, eventNumber: 1, clickCount: 1, pressure: 1)!)
                }
                render(); drain()
            }
            for row in [0, 1, 2, 0, 1, 2] {
                try click("Automatically check", row, count: 3)
                expected[row].toggle()
                precondition(values() == expected, "Toggle \(row): \(values()) vs \(expected)")
                panel.orderOut(nil)
                panel.contentView = nil
            }
            print("PASS: three independent checkbox clicks and reverse clicks across recreated Settings views")
            try click("Check for All Updates", 0, count: 1)
            settle()
            precondition(coordinator.results[.driver] == .available("9.1.0"))
            precondition(coordinator.results[.engine] == .current && coordinator.results[.gui] == .current)
            try click("Update Driver", 0, count: 1)
            wait { panel.attachedSheet != nil }
            panel.endSheet(panel.attachedSheet!, returnCode: .alertFirstButtonReturn)
            wait { panel.attachedSheet == nil }; render(); drain()
            precondition(state!.driver == "9.0.0" && values() == expected)
            print("PASS: Check for All Updates, compatible driver offer, Update Driver and Cancel")
            updates.guiAutomatic = false
            tab = "Offboarding"; render(); drain()
            let menu = item.menu!
            precondition(progress == nil && menu.items[2].isEnabled && menu.items.last!.isEnabled,
                         "Cancel must restore the dropdown after driver review")
            menu.performActionForItem(at: 2); render(); drain()
            precondition(tab == "Onboarding" && !revealMenuUpdates)
            precondition(coordinator.menuSummary!.contains("No components"))
            precondition(descendants(panel.contentView!).compactMap { $0 as? NSScrollView }
                .contains { $0.contentView.bounds.minY > 0 })
            updates.guiAutomatic = true; render()
            precondition(coordinator.menuSummary == nil, "Stale disabled summary after enabling GUI")
            print("PASS: empty selection opens General at Updates and clears on preference change")
        case "restart":
            precondition(!updates.guiAutomatic && !updates.driverAutomatic)
            check("upToDate", previews: 1)
            precondition(count() == before + 1 && alerts.titles.isEmpty && alerts.prompts == 0)
            guard !exists("delivered") else { print("FAIL: previous stable alert survived preview-only restart"); exit(1) }
            act("updateChecks", "false"); blocked()
            updates.driverAutomatic = true
            store.synchronize()
            print("PASS: preview only, no promotion, prior alert dismissed, runtime disable")
        case "disabled":
            precondition(updates.driverAutomatic && !updates.guiAutomatic)
            guard case .failed(let error) = coordinator.results[.driver], error.contains("GitHub") else { fatalError("Expected offline driver") }
            precondition(guiUpdater.phase == .idle)
            updates.driverAutomatic = false
            check("disabled"); blocked(); precondition(count() == before && !exists("delivered"))
            act("updateChecks", "true"); check("unchecked")
            write("feed", "late"); act("tick"); check("checking"); wait { exists("started") }
            act("updateChecks", "false"); check("disabled"); write("resume", "yes"); wait { exists("finished") }
            blocked(); precondition(count() == before + 1)
            write("feed", "stable")
            coordinator.checkAll(); coordinator.checkAll()
            drain(); settle()
            wait { coordinator.results[.gui] == .current }
            precondition(coordinator.results[.engine] == .available("1.13.0"))
            precondition(coordinator.results[.driver] == .failed(error))
            let requests = try String(contentsOfFile: "driverRequests", encoding: .utf8)
            precondition(requests == "driver\ndriver\n")
            precondition(!state!.kanataUpdate.enabled && count() == before + 2)
            precondition(actionableVersion == "1.13.0")
            precondition(alerts.prompts == 0 && offeredVersion == nil)
            write("online", "yes")
            coordinator.check(.driver)
            drain(); settle()
            precondition(coordinator.results[.driver] == .current, String(describing: coordinator.results))
            precondition(count() == before + 2 && !state!.kanataUpdate.enabled)
            act("updateChecks", "false")
            act("updateChecks", "true"); check("unchecked")
            write("feed", "current"); act("tick"); settle(); check("upToDate")
            precondition(count() == before + 3)
            updates.guiAutomatic = true
            store.synchronize()
            print("PASS: disabled launch + wake quiet; late page discarded; manual check-all dedup and partial failure; fresh check current")
        case "enabled":
            precondition(updates.guiAutomatic && !updates.driverAutomatic)
            wait { coordinator.results[.gui] == .current }
            precondition(coordinator.results[.driver] == nil)
            check("available"); precondition(count() == before + 1)
            write("feed", "failed"); item.menu!.performActionForItem(at: 2)
            precondition(coordinator.results[.gui] == .checking && coordinator.results[.engine] == .checking)
            drain(); settle(); check("failed")
            wait { coordinator.results[.gui] == .current }
            precondition(coordinator.results[.driver] == nil && coordinator.menuSummary!.contains("check failed"))
            precondition(!state!.kanataUpdate.error.isEmpty)
            write("feed", "mixed"); act("checkKanataUpdate"); settle(); check("available", previews: 1)
            precondition(count() == before + 3 && alerts.prompts == 0 && alerts.titles.isEmpty)
            precondition(!exists("downloaded") && !exists("confirmed"))
            downloadUpdate(state!.kanataUpdate.latest!); drain()
            precondition(exists("downloaded") && state!.kanataStage?.version == "1.13.0" && !exists("confirmed"))
            let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 640, height: 580), styleMask: [.titled], backing: .buffered, defer: false)
            win.ignoresMouseEvents = true
            window = win
            for response: NSApplication.ModalResponse in [.alertFirstButtonReturn, .alertSecondButtonReturn] {
                installStagedKanata(state!); wait { win.attachedSheet != nil }
                precondition(!exists("confirmed"))
                win.endSheet(win.attachedSheet!, returnCode: response)
                wait { win.attachedSheet == nil }; RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.3)); drain()
                precondition(exists("confirmed") == (response == .alertSecondButtonReturn))
            }
            let payload = try JSONDecoder().decode([String:String].self, from: Data(contentsOf: URL(fileURLWithPath: "confirmed")))
            precondition(payload == ["version":"1.13.0", "variant":"Standard", "driver":"9.1.0", "approval":""])
            send("tick")
            send("updateChecks", "false")
            for menu in [NSApp.mainMenu!.items[0].submenu!, item.menu!] {
                precondition(!menu.items.contains { $0.title == "Update..." && !$0.isHidden })
            }
            drain(); check("disabled")
            precondition(count() == before + 3)
            print("PASS: enabled restart + dedup, failed → mixed, stable stage, Cancel / confirm, queued tick during disable")
        default: fatalError()
        }
    }
}
@main struct Runner {
    @MainActor static func main() throws {
        _ = NSApplication.shared
        NSApp.setActivationPolicy(.prohibited)
        let phase = CommandLine.arguments[1], suite = CommandLine.arguments[2]
        if phase == "cleanup" { UserDefaults(suiteName: suite)!.removePersistentDomain(forName: suite); return }
        try Agent().probe(phase, suite)
    }
}
''')
    subprocess.run(['cargo', 'build', '--offline', '--locked', '--lib', '--quiet'], check=True,
                   env=dict(os.environ, CARGO_TARGET_DIR=str(Path.cwd()/'target'), RUSTFLAGS='-A dead_code -A unused_imports'))
    subprocess.run('xcrun --sdk macosx swiftc -parse-as-library -swift-version 5 -warnings-as-errors -target arm64-apple-macosx14.0 -import-objc-header macos/Bridge.h macos/App.swift macos/GUIUpdater.swift macos/GUIInstaller.swift macos/KanataUpdates.swift macos/IconSelection.swift macos/OnboardingTools.swift macos/Privacy.swift target/debug/libkanata_gui.a -o probe'.split(), check=True)
    suite = 'dev.kanata-gui.qa.' + str(uuid.uuid4())
    try:
        for phase in ['initial', 'restart', 'disabled', 'enabled', 'preferences']:
            if phase == 'disabled':
                Path('delivered').write_text('previous stable alert')
            if phase == 'preferences':
                settings = Path('private/settings.json')
                settings.write_text(json.dumps(dict(json.loads(settings.read_text()), engine='1.13.0', driver='9.0.0')))
            subprocess.run(['./probe', phase, suite], check=True, timeout=30)
            assert json.loads(Path('private/settings.json').read_text()).get('update_checks', True) == (phase in ('initial', 'disabled'))
    finally:
        subprocess.run(['./probe', 'cleanup', suite], check=True)
        os.chdir(base)