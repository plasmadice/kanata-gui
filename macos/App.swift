import AppKit
import ServiceManagement
import UniformTypeIdentifiers
import UserNotifications
import SwiftUI

private struct Snapshot: Decodable, Equatable {
    struct Device: Decodable, Equatable {
        let name: String
        let enabled, connected, overridden, known, hashLocked, byName: Bool
        let blockedHashes: [String]
    }

    let running, installed, helper, `extension`, driverHelper: Bool
    let input, access, config, valid, error, notice: String
    let livePrivacy: Int32
    let accessAction, lostGrant: String
    let engine, driver, installedEngine, installedDriver: String
    let variant, installedVariant, recommended: String
    struct Change: Decodable, Equatable {
        let engine, driver, variant, token: String
        let setup: Bool
    }
    struct KanataStage: Decodable, Equatable {
        let version, driver, variant, config, output: String
        let valid: Bool?
    }
    let kanataStage: KanataStage?
    let change: Change?
    let reviewHash, profileReview: String?
    struct KanataUpdate: Decodable, Equatable {
        struct Release: Codable, Equatable {
            struct Asset: Codable, Equatable {
                let name, url: String
                let size: UInt64
                let sha256: String?
            }
            let version, changelog: String
            let asset: Asset?
        }
        let enabled: Bool
        let installed, status, error: String
        let downloadError: String?
        let latest: Release?
        let prereleases: [Release]
    }
    let kanataUpdate: KanataUpdate
    struct DriverUpdate: Decodable, Equatable {
        let checking, checked: Bool
        let installed, notice: String
        let available, error: String?
    }
    let driverUpdate: DriverUpdate
    let engines, drivers: [String]
    let interval: Int
    let watch, reload, autoStart: Bool
    let logs: [String]
    let report: String
    let capture: Bool
    struct NativeDevice: Decodable, Equatable {
        let hash, vendor, product, name: String
        let virtualDevice: Bool
    }
    let selected: Bool
    let native: [NativeDevice]
    let listError, saveToken: String
    let devices: [Device]

    var control: String { running ? "Pause" : "Resume" }
    var status: String {
        if running { return "Kanata running" }
        if installedEngine.isEmpty { return "Set up Kanata" }
        if !lostGrant.isEmpty { return lostGrant == "input" ? "Paused · Check Input Monitoring" : "Paused · Check Accessibility" }
        return "Kanata stopped"
    }
    var canToggle: Bool { running || (helper && `extension` && driverHelper && !config.isEmpty) }
    var file: String { URL(fileURLWithPath: config).lastPathComponent }
}

private func request(_ action: String, _ value: String) throws -> Snapshot {
    dispatchPrecondition(condition: .notOnQueue(.main))
    let data = try JSONEncoder().encode(["action": action, "value": value])
    guard let reply = String(decoding: data, as: UTF8.self).withCString({ kg_request($0) }) else {
        throw CocoaError(.fileReadUnknown, userInfo: [NSLocalizedDescriptionKey: "Kanata didn’t respond."])
    }
    defer { kg_free(reply) }
    return try JSONDecoder().decode(Snapshot.self, from: Data(bytes: reply, count: strlen(reply)))
}

@main @MainActor
private final class Agent: NSObject, NSApplicationDelegate, NSWindowDelegate, UNUserNotificationCenterDelegate, ObservableObject {
    @Published var icons = IconSelection.load() {
        didSet {
            guard oldValue != icons else { return }
            icons.save()
            applyIcons()
        }
    }
    @Published var library = ConfigLibrary()
    @Published var tab = "Onboarding"
    @Published var revealEngineUpdates = false
    @Published var revealMenuUpdates = false
    private let guide = PermissionPanel()
    private let permissionWatch = PermissionWatch()
    let guiUpdater = GUIUpdater()
    lazy var coordinator = UpdateCoordinator { [weak self] in self?.startCheck($0) }
    private var driverCheckQueued = false
    private var engineCheckQueued = false

    private func startCheck(_ component: UpdateComponent) {
        switch component {
        case .gui:
            guiUpdater.check { [weak self] phase in
                switch phase {
                case .available(let version): self?.coordinator.report(.gui, .available(version))
                case .current: self?.coordinator.report(.gui, .current)
                case .failed(let error): self?.coordinator.report(.gui, .failed(error))
                default: self?.coordinator.report(.gui, .failed("GUI check interrupted."))
                }
            }
        case .engine:
            guard !quitting else { coordinator.report(.engine, .failed("Quitting.")); return }
            engineCheckQueued = true
            send("checkKanataUpdate")
        case .driver:
            guard !quitting else { coordinator.report(.driver, .failed("Quitting.")); return }
            driverCheckQueued = true
            send("checkDriverUpdate")
        }
    }

    private func reportDriver(_ update: Snapshot.DriverUpdate) {
        // A preceding tick may still contain the last offer. Repeated snapshots
        // must not move the next automatic check six hours into the future.
        guard !driverCheckQueued, !update.checking, update.checked else { return }
        let result = update.error.map(UpdateResult.failed) ?? update.available.map(UpdateResult.available) ?? .current
        if coordinator.results[.driver] != result { coordinator.report(.driver, result) }
    }

    private func reportEngine(_ update: Snapshot.KanataUpdate) {
        guard !engineCheckQueued else { return } // Ignore ticks queued before a manual request.
        let result: UpdateResult
        switch update.status {
        case "checking": result = .checking
        case "upToDate": result = .current
        case "available": result = update.latest.map { .available($0.version) } ?? .failed("Missing release.")
        case "failed": result = .failed(update.error)
        case "notInstalled": result = .failed("Set up Kanata before checking for updates.")
        default: result = .idle
        }
        coordinator.report(.engine, result)
    }
    func applicationWillTerminate(_ notification: Notification) {
        permissionWatch.stop()
        guiUpdater.applicationWillTerminate()
    }
    private var menuIcon: NSImage?
    private let updateItem = NSMenuItem(title: "Update...", action: #selector(showUpdates), keyEquivalent: "")
    @Published var updates = UpdatePreferences() {
        didSet { updateOffer() }
    }
    private var disablingUpdates = false
    private(set) var offeredVersion: String?
    private var notificationTask: Task<Void, Never>?
    // UserNotifications requires an app bundle; standalone Swift fixtures have none.
    private let notificationCenter = Bundle.main.bundleIdentifier == nil ? nil : UNUserNotificationCenter.current()
    @Published private(set) var state: Snapshot? {
        didSet { updateOffer(firstSnapshot: oldValue == nil) }
    }
    @Published private(set) var progress: String?
    @Published private(set) var failure = ""
    @Published private(set) var notice = ""
    private let queue = DispatchQueue(label: "dev.kanata-gui.app.requests", qos: .utility)
    private var pending = 0
    private var quitting = false
    private var window: NSWindow?
    private var settingsFrame: NSRect?
    private var releaseSettings: DispatchWorkItem?
    private lazy var item = NSStatusBar.system.statusItem(withLength: NSStatusItem.squareLength)

    static func main() {
        let app = NSApplication.shared
        let agent = Agent()
        app.delegate = agent
        withExtendedLifetime(agent) { app.run() }
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        UserDefaults.standard.register(defaults: ["warnOnQuit": true])
        notificationCenter?.delegate = self
        let bar = NSMenu()
        let app = NSMenu()
        app.addItem(withTitle: "Settings…", action: #selector(showSettings), keyEquivalent: ",").target = self
        updateItem.target = self
        updateItem.isHidden = offeredVersion == nil
        app.addItem(updateItem)
        app.addItem(withTitle: "Quit Kanata GUI", action: #selector(quit), keyEquivalent: "q").target = self
        let file = NSMenu(title: "File")
        file.addItem(withTitle: "Close", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        let edit = NSMenu(title: "Edit")
        edit.addItem(withTitle: "Cut", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        edit.addItem(withTitle: "Copy", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        edit.addItem(withTitle: "Paste", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        edit.addItem(withTitle: "Select All", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        for menu in [app, file, edit] {
            bar.addItem(withTitle: menu.title, action: nil, keyEquivalent: "").submenu = menu
        }
        NSApp.mainMenu = bar

        NSWorkspace.shared.notificationCenter.addObserver(self, selector: #selector(wake),
            name: NSWorkspace.didWakeNotification, object: nil)
        Timer.scheduledTimer(timeInterval: 1, target: self, selector: #selector(tick),
                             userInfo: nil, repeats: true).tolerance = 0.2
        applyIcons()
        send("tick")
        let login = NSAppleEventManager.shared().currentAppleEvent?
            .paramDescriptor(forKeyword: keyAEPropData)?.enumCodeValue == keyAELaunchedAsLogInItem
        let background = login || CommandLine.arguments.contains("--background")
        // Switching to accessory on a normal launch loses Launch Services’ activation.
        if background {
            NSApp.setActivationPolicy(.accessory)
        } else {
            showSettings()
        }
        #if KG_SMOKE
        DispatchQueue.main.asyncAfter(deadline: .now() + 2) { [self] in
            guard let s = state else { fatalError("No decoded snapshot: \(failure)") }
            precondition(s.config.isEmpty && !s.running)
            if background {
                precondition(NSApp.activationPolicy() == .accessory && window == nil)
            } else {
                precondition(NSApp.isActive && window?.isKeyWindow == true)
            }
            showSettings()
            precondition(NSApp.activationPolicy() == .regular && window?.isVisible == true)
            window?.performClose(nil)
            precondition(NSApp.activationPolicy() == .accessory)
            showSettings()
            precondition(NSApp.activationPolicy() == .regular)
            send("logs")
            DispatchQueue.main.asyncAfter(deadline: .now() + 2) { [self] in
                guard let s=state else {fatalError("Lost state")}
                precondition(s.report.contains("engine:") && !s.logs.isEmpty)
                print("PASS: regular, accessory, regular · \(s.logs.count) manager events · \(s.report)")
                NSApp.terminate(nil)
            }
        }
        #endif
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        showSettings()
        return true
    }

    @objc private func tick(_ timer: Timer) {
        guard pending == 0 else { return }
        let visible = !NSApp.isHidden && window?.isVisible == true && window?.isMiniaturized == false
        let checking = (tab == "Onboarding" && visible) || guide.visible
        let settingsActive = NSWorkspace.shared.frontmostApplication?.bundleIdentifier == "com.apple.systempreferences"
        let context = settingsActive ? "settingsActive" : (visible ? "" : "background")
        send("tick", checking ? "onboarding" : context)
    }
    @objc private func wake(_ notification: Notification) { send("wake") }
    @objc private func quit() { if progress == nil { NSApp.terminate(nil) } }
    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        guard progress == nil, !quitting, guiUpdater.phase != .installing,
              guiUpdater.phase != .downloading else { return .terminateCancel }
        let defaults = UserDefaults.standard
        guard defaults.bool(forKey: "stopOnQuit") else { return .terminateNow }
        quitting = true
        if defaults.bool(forKey: "warnOnQuit") {
            let alert = NSAlert()
            alert.alertStyle = .warning
            alert.messageText = "Stop Kanata and quit?"
            alert.informativeText = "Quitting Kanata GUI will stop remapping. To keep it running, close Settings instead."
            alert.showsSuppressionButton = true
            alert.suppressionButton?.title = "Don’t warn me again"
            alert.addButton(withTitle: "Cancel").keyEquivalent = "\r"
            alert.addButton(withTitle: "Stop Kanata and Quit").keyEquivalent = ""
            guard alert.runModal() == .alertSecondButtonReturn else {
                quitting = false
                return .terminateCancel
            }
            if alert.suppressionButton?.state == .on { defaults.set(false, forKey: "warnOnQuit") }
        }
        queue.async {
            let result = Result { try request("stopForQuit", "") }
            // Termination runs a modal loop that can block DispatchQueue.main.
            RunLoop.main.perform(inModes: [.common, .modalPanel]) { [self] in
                MainActor.assumeIsolated {
                    if case .success(let next) = result, next.error.isEmpty, !next.running {
                        NSApp.reply(toApplicationShouldTerminate: true)
                        return
                    }
                    NSApp.reply(toApplicationShouldTerminate: false)
                    quitting = false
                    failure = "Couldn’t confirm Kanata stopped. Check the control helper or turn off “Stop Kanata when this app quits” in General → Startup."
                    updateMenu()
                    showSettings()
                }
            }
        }
        return .terminateLater
    }
    @objc private func openConfig() { send("openConfig") }
    @objc private func toggle() {
        if let state { send(state.running ? "pause" : "resume") }
    }

    func windowWillClose(_ notification: Notification) {
        guard let closing = notification.object as? NSWindow, closing === window else { return }
        guide.close()
        NSApp.setActivationPolicy(.accessory)
        // Keep a quick reopen cheap, but don't retain an idle SwiftUI graph.
        releaseSettings?.cancel()
        let release = DispatchWorkItem { [weak self, weak closing] in
            guard let self, let closing, closing === self.window,
                  !closing.isVisible, closing.attachedSheet == nil else { return }
            self.settingsFrame = closing.frame
            closing.contentViewController = nil
            self.window = nil
        }
        releaseSettings = release
        DispatchQueue.main.asyncAfter(deadline: .now() + 3, execute: release)
    }

    @objc func checkEnabledUpdates() {
        guard !quitting else { return }
        coordinator.checkEnabled(updates, engine: !disablingUpdates && state?.kanataUpdate.enabled == true)
        tab = "Onboarding"
        revealMenuUpdates = true
        showSettings()
    }

    @objc private func showUpdates() {
        tab = "Onboarding"
        revealEngineUpdates = true
        showSettings()
    }

    @objc private func showSettings() {
        releaseSettings?.cancel()
        releaseSettings = nil
        if NSApp.activationPolicy() != .regular {
            NSApp.setActivationPolicy(.regular)
            applyIcons()
        }
        if window == nil {
            let view = SettingsView(agent: self)
            let panel = NSWindow(contentViewController: NSHostingController(rootView: view))
            panel.title = "Kanata Settings"
            panel.styleMask = [.titled, .closable, .miniaturizable, .resizable]
            panel.delegate = self
            panel.isReleasedWhenClosed = false
            panel.setContentSize(NSSize(width: 640, height: 580))
            if let settingsFrame {
                let screen = NSScreen.screens.first { $0.frame.contains(NSPoint(x: settingsFrame.midX, y: settingsFrame.midY)) }
                panel.setFrame(panel.constrainFrameRect(settingsFrame, to: screen ?? panel.screen), display: false)
            } else {
                panel.center()
            }
            window = panel
        }
        if tab == "Onboarding" && (window?.isVisible != true || window?.isMiniaturized == true) {
            send("onboarding")
        }
        window?.deminiaturize(nil)
        NSApp.activate()
        window?.makeKeyAndOrderFront(nil)
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
        willPresent notification: UNNotification) async -> UNNotificationPresentationOptions {
        await offeredVersion == nil ? [] : [.banner, .list]
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter,
        didReceive response: UNNotificationResponse) async {
        if response.actionIdentifier == UNNotificationDefaultActionIdentifier { await showUpdates() }
    }

    // Manual results remain actionable in Settings without opting into alerts.
    var actionableVersion: String? {
        guard !disablingUpdates, let update = state?.kanataUpdate, update.status == "available" else { return nil }
        return updates.offer(update.latest?.version)
    }

    private func updateOffer(firstSnapshot: Bool = false) {
        let update = state?.kanataUpdate
        let version = update?.enabled == true ? actionableVersion : nil
        // Notification Center can still hold a previous launch’s offer.
        guard firstSnapshot || version != offeredVersion else { return }
        offeredVersion = version
        updateItem.isHidden = version == nil
        applyIcons()
        notificationTask?.cancel()
        guard let center = notificationCenter else { return }
        func clearNotification() {
            let ids = [UpdatePreferences.notificationID]
            center.removePendingNotificationRequests(withIdentifiers: ids)
            center.removeDeliveredNotifications(withIdentifiers: ids)
        }
        clearNotification()
        guard let version, let request = updates.notification(for: version) else { return }
        notificationTask = Task {
            do {
                guard !Task.isCancelled, try await center.requestAuthorization(options: [.alert]),
                      !Task.isCancelled else { return }
                try await center.add(request)
                if Task.isCancelled {
                    if offeredVersion == nil { clearNotification() }
                    return
                }
                updates.didNotify(version)
            } catch {
                if !Task.isCancelled { NSLog("Kanata update notification failed: %@", error.localizedDescription) }
            }
        }
    }

    private func applyIcons() {
        let paused = state?.running == false
        NSApp.applicationIconImage = icons.dock.image(points: 512, paused: paused)
        NSApp.dockTile.badgeLabel = offeredVersion == nil ? nil : "1"
        menuIcon = icons.app.image(points: 20, paused: paused)
        if offeredVersion != nil { menuIcon = menuIcon?.withUpdateDot() }
        updateMenu()
    }

    private func updateMenu() {
        let title = progress ?? state?.status ?? (failure.isEmpty ? "Checking Kanata…" : "Kanata unavailable")
        let symbol = !failure.isEmpty ? "exclamationmark.triangle" :
            (state?.running == true ? "keyboard.fill" : "keyboard")
        let description = "Kanata: \(title)" + (offeredVersion.map { " · Update available: \($0)" } ?? "")
        menuIcon?.accessibilityDescription = description
        item.button?.image = menuIcon ?? NSImage(systemSymbolName: symbol, accessibilityDescription: description)
        item.button?.toolTip = description
        let menu = NSMenu()
        menu.autoenablesItems = false
        func add(_ label: String, _ selector: Selector?, _ key: String = "", enabled: Bool = true) {
            let row = menu.addItem(withTitle: label, action: selector, keyEquivalent: key)
            row.target = self
            row.isEnabled = enabled && selector != nil
        }
        add(state?.control ?? "Resume", #selector(toggle), enabled: state?.canToggle == true && progress == nil)
        add("Kanata GUI \(guiUpdater.installed)", nil)
        add("Check for updates", #selector(checkEnabledUpdates), enabled: progress == nil)
        menu.addItem(.separator())
        add(title, nil)
        if !failure.isEmpty { add("View Error…", #selector(showSettings)) }
        add("Open Config", #selector(openConfig), enabled: state?.config.isEmpty == false && progress == nil)
        menu.addItem(.separator())
        add("Settings…", #selector(showSettings), ",")
        if offeredVersion != nil { add("Update...", #selector(showUpdates)) }
        add("Quit Kanata GUI", #selector(quit), "q", enabled: progress == nil)
        item.menu = menu
    }

    func dismissMessage() {
        failure = ""
        notice = ""
        updateMenu()
    }

    func send(_ action: String, _ value: String = "") {
        guard !quitting || action == "permissionLoss" else { return }
        if guiUpdater.busy || guiUpdater.backup != nil,
           ["applyComponents", "planDriverUpdate", "install", "installKanata", "downloadKanata", "offboard"].contains(action) {
            failure = "Finish updating Kanata GUI before changing components."
            return
        }
        // Tab reads, like onboarding, must not spin/disable the whole form or
        // dismiss feedback. Explicit Refresh still uses the normal busy state.
        let tabRead = value == "tab" && (action == "refresh" || action == "logs")
        if action == "tick", !quitting, progress == nil { coordinator.schedule(updates) }
        let automatic = tabRead || action == "checkKanataUpdate" || action == "checkDriverUpdate"
            || action == "tick" || action == "wake" || action == "onboarding" || action == "permissionLoss"
        if !automatic {
            guard progress == nil else { return }
            progress = ["applyComponents": "Pausing and applying selection…", "install": "Preparing and installing…", "offboard": "Removing components…",
                        "pause": "Pausing…", "resume": "Resuming…", "restart": "Restarting…",
                        "installKanata": "Verifying and installing Kanata…", "reviewKanata": "Reviewing profile…",
                        "downloadKanata": "Downloading and verifying Kanata…", "testKanata": "Checking config with staged Kanata…",
                        "localEngine": "Verifying Kanata…", "localDriver": "Verifying driver…",
                        "review": "Preparing profile…", "check": "Checking config…", "refresh": "Checking devices…",
                        "access": "Requesting engine access…", "capture": "Enabling error capture…"][action] ?? "Updating…"
            dismissMessage()
        }
        // An older tick can return while the preference is queued.
        if action == "updateChecks", value == "false" {
            disablingUpdates = true
            updateOffer()
        }
        pending += 1
        queue.async {
            let result = Result { try request(action, value) }
            DispatchQueue.main.async { [self] in
                pending -= 1
                if action == "checkKanataUpdate" { engineCheckQueued = false }
                if action == "checkDriverUpdate" { driverCheckQueued = false }
                if !automatic { progress = nil }
                if action == "updateChecks" { disablingUpdates = false }
                let first = state == nil
                switch result {
                case .success(let next):
                    reportEngine(next.kanataUpdate)
                    reportDriver(next.driverUpdate)
                    if next.error.isEmpty && window?.isVisible == true && (action == "input" || action == "access") {
                        guide.present(file: URL(fileURLWithPath: "/Library/KanataGUI/kanata"),
                                      pane: action == "input" ? "Input Monitoring" : "Accessibility")
                    }
                    permissionWatch.monitor(running: next.running) { [weak self] grant in
                        self?.send("permissionLoss", grant)
                    }
                    if action == "tick", value == "onboarding", let message = guide.update(next.livePrivacy) {
                        notice = message
                        DispatchQueue.main.asyncAfter(deadline: .now() + 4) { [weak self] in
                            if self?.notice == message { self?.notice = "" }
                        }
                    }
                    if action == "offboard", next.error.isEmpty, next.notice == "Removed managed components." {
                        library.reset()
                        state = next
                        updates.reset()
                        IconSelection.reset()
                        UserDefaults.standard.removeObject(forKey: "stopOnQuit")
                        UserDefaults.standard.removeObject(forKey: "warnOnQuit")
                        let service = SMAppService.mainApp
                        if service.status == .enabled || service.status == .requiresApproval {
                            do { try service.unregister() } catch {
                                failure = "Components removed. Turn off the login item in System Settings."
                                updateMenu()
                                return
                            }
                        }
                        quit()
                        return
                    }
                    if automatic && state == next { return }
                    if !automatic || first || action == "permissionLoss" || (next.lostGrant != state?.lostGrant && !next.lostGrant.isEmpty) || (!next.error.isEmpty && next.error != state?.error) { failure = next.error }
                    if !automatic || first || (!next.notice.isEmpty && next.notice != state?.notice) { notice = next.notice }
                    if next.error.isEmpty && (next.change != nil || next.reviewHash != nil) {
                        // This branch skips the normal refresh below. Cancel sends no
                        // follow-up request, so don't leave the menu stuck on Updating…
                        updateMenu()
                        confirm(next, removing: false, updating: action == "reviewKanata")
                        return
                    }
                    let iconChanged = state?.running != next.running
                    if next.selected && library.notes[next.config] == nil { library.add([next.config]) }
                    if state != next || action == "updateChecks" { state = next }
                    if iconChanged { applyIcons() }
                    if action == "applyComponents", next.error.isEmpty, !next.running, !next.installed || !next.helper {
                        if next.variant == "Standard" { send("install") }
                        else if next.selected { send("review") }
                    }
                case .failure(let error):
                    if !driverCheckQueued, coordinator.results[.driver] == .checking {
                        coordinator.report(.driver, .failed(error.localizedDescription))
                    }
                    if !engineCheckQueued { coordinator.report(.engine, .failed(error.localizedDescription)) }
                    state = nil
                    failure = "Couldn’t read Kanata’s status. \(error.localizedDescription)"
                }
                updateMenu()
                if !automatic && !failure.isEmpty { showSettings() }
            }
        }
    }

    func showManagerGuide() {
        kg_show_privacy(2)
        guide.present(file: Bundle.main.bundleURL, pane: "Accessibility")
    }

    func saveExclusions(_ snapshot: Snapshot) {
        guard let window, !snapshot.saveToken.isEmpty else { return }
        let review = snapshot.devices.filter(\.overridden).map {
            ($0.byName ? "Allow: " : "Exclude: ") + $0.name
        }.joined(separator: "\n")
        let alert = NSAlert()
        alert.messageText = "Save macOS exclusions to \(snapshot.file)?"
        alert.informativeText = "\(snapshot.config)\n\n\(review)\n\nOnly macos-dev-names-exclude will change. The original will be kept as a .bak file next to your config."
        alert.addButton(withTitle: "Cancel").keyEquivalent = "\r"
        alert.addButton(withTitle: "Save to Config")
        alert.beginSheetModal(for: window) { response in
            if response == .alertSecondButtonReturn { self.send("saveExclusions", snapshot.saveToken) }
        }
    }

    func confirmLocal(driver: Bool) {
        guard let window else { return }
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = driver ? "Load a local driver?" : "Load a local Kanata release?"
        alert.informativeText = "Loading local files is experimental. Avoid drivers that aren’t readily available from the official releases. An incompatible driver can interrupt keyboard input. A verified catalog match will be cached. You’ll confirm before changing components."
        alert.addButton(withTitle: "Cancel").keyEquivalent = "\r"
        alert.addButton(withTitle: "Choose File…")
        alert.beginSheetModal(for: window) { response in
            if response == .alertSecondButtonReturn { self.chooseFile(action: driver ? "localDriver" : "localEngine") }
        }
    }

    func describe(_ path: String) {
        guard let window, let description = library.notes[path] else { return }
        let alert = NSAlert()
        alert.messageText = "Configuration description"
        alert.informativeText = (path as NSString).abbreviatingWithTildeInPath
        let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 340, height: 24))
        field.placeholderString = "Optional, e.g. Laptop keyboard"
        field.stringValue = description
        field.setAccessibilityLabel("Description")
        alert.accessoryView = field
        alert.window.initialFirstResponder = field
        alert.addButton(withTitle: "Save")
        alert.addButton(withTitle: "Cancel")
        alert.beginSheetModal(for: window) { response in
            if response == .alertFirstButtonReturn { self.library.describe(path, field.stringValue) }
        }
    }

    func chooseFile(action: String = "select") {
        guard let window else { return }
        let panel = NSOpenPanel()
        if action == "localDriver" {
            panel.title = "Choose a VirtualHID driver package"
            panel.allowedContentTypes = [.init(filenameExtension: "pkg") ?? .data]
        } else {
            panel.title = action == "localEngine" ? "Choose a Kanata binary or release ZIP" : "Add Kanata configurations"
        }
        panel.prompt = action == "select" ? "Add" : "Choose"
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = action == "select"
        panel.beginSheetModal(for: window) { result in
            guard result == .OK, let first = panel.urls.first else { return }
            if action == "select" {
                self.library.add(panel.urls.map(\.path))
                guard let state = self.state, !state.selected, !state.running else { return }
            }
            self.send(action, first.path)
        }
    }

    func downloadUpdate(_ release: Snapshot.KanataUpdate.Release) {
        do {
            let data = try JSONEncoder().encode(release)
            send("downloadKanata", String(decoding: data, as: UTF8.self))
        } catch { failure = "Couldn’t prepare this download. Check for updates again." }
    }

    func installStagedKanata(_ snapshot: Snapshot) {
        guard let stage = snapshot.kanataStage, stage.version == actionableVersion,
              stage.variant == snapshot.variant else { failure = "Download the current update first."; return }
        if snapshot.variant == "cmd_allowed" { send("reviewKanata") }
        else { confirm(snapshot, removing: false, updating: true) }
    }

    func confirm(_ snapshot: Snapshot, removing: Bool, updating: Bool = false) {
        guard let window else { return }
        let alert = NSAlert()
        alert.alertStyle = .warning
        let change = snapshot.change
        let commands = !removing && change == nil && snapshot.variant == "cmd_allowed"
        let candidate = updating ? snapshot.kanataStage : nil
        if updating && candidate == nil { failure = "Download Kanata again."; return }
        let engine = candidate?.version ?? change?.engine ?? snapshot.engine
        let kind = change?.variant ?? snapshot.variant
        let driver = candidate?.driver ?? change?.driver ?? snapshot.driver
        let setup = change?.setup ?? true
        let pause = snapshot.running ? "Pause & " : ""
        var button = pause + (setup ? "Set Up" : "Apply")
        alert.messageText = change == nil ? "Set up Kanata?" : "Change Kanata components?"
        if updating {
            alert.messageText = "Install the staged Kanata update?"
            button = pause + "Install Update"
        }
        var details = ["Kanata \(engine) (\(kind))\nVirtual keyboard driver \(driver)"]
        if snapshot.running { details.append("Kanata will pause before the change and stay paused until you choose Resume.") }
        if setup {
            details.append("Setup will download any missing files, verify them, and ask for administrator approval to install them.")
            if change != nil || engine != snapshot.installedEngine || kind != snapshot.installedVariant || driver != snapshot.installedDriver {
                details.append("Changing the Kanata binary may require granting Input Monitoring and Accessibility permissions again.")
            }
            if driver != snapshot.installedDriver { details.append("macOS may also ask you to approve the driver extension.") }
            if kind == "cmd_allowed" && !commands {
                details.append("Commands can run as root. You must select and approve a self-contained profile before installation.")
                button = pause + (snapshot.selected ? "Review…" : "Select")
            }
        } else { details.append("These components are already installed. No download or setup is needed.") }
        alert.addButton(withTitle: "Cancel").keyEquivalent = "\r"
        if removing {
            alert.messageText = "Remove Kanata components?"
            details = ["This stops remapping, removes the managed components and quits Kanata. Your config file stays in place."]
        } else if commands {
            guard let profile = snapshot.profileReview, snapshot.reviewHash != nil else { return }
            alert.messageText = "Install cmd_allowed and approve this profile?"
            details.append("Commands can run as root. Review the entire profile. Don’t approve commands that use writable scripts or untrusted input. Changes require approval again.")
            let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 440, height: 200))
            scroll.hasVerticalScroller = true
            let text = NSTextView(frame: scroll.contentView.bounds)
            text.isEditable = false
            text.isRichText = false
            text.isVerticallyResizable = true
            text.autoresizingMask = [.width]
            text.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
            text.string = profile
            scroll.documentView = text
            alert.accessoryView = scroll
        }
        alert.informativeText = details.joined(separator: "\n\n")
        let accept = alert.addButton(withTitle: removing ? "Remove" : (commands ? "Approve & Install" : button))
        accept.keyEquivalent = ""
        accept.hasDestructiveAction = removing || commands
        alert.beginSheetModal(for: window) { response in
            guard response == .alertSecondButtonReturn else { return }
            guard self.state?.engine == snapshot.engine, self.state?.driver == snapshot.driver,
                  self.state?.running == snapshot.running || removing,
                  self.state?.variant == snapshot.variant, self.state?.config == snapshot.config else {
                self.failure = "The selected releases changed. Review them and try again."
                return
            }
            if let candidate {
                let selection = ["version": engine, "driver": driver, "variant": kind, "approval": snapshot.reviewHash ?? ""]
                guard self.actionableVersion == candidate.version, self.state?.kanataStage == candidate,
                      let data = try? JSONEncoder().encode(selection) else {
                    self.failure = "The staged update changed. Review it again."
                    return
                }
                self.send("installKanata", String(decoding: data, as: UTF8.self))
            } else if let change { self.send("applyComponents", change.token) }
            else { self.send(removing ? "offboard" : "install", snapshot.reviewHash ?? "") }
        }
    }
}

private struct SettingsView: View {
    @ObservedObject var agent: Agent
    @ObservedObject private var gui: GUIUpdater
    @ObservedObject private var checks: UpdateCoordinator

    init(agent: Agent) {
        self.agent = agent
        self.gui = agent.guiUpdater
        self.checks = agent.coordinator
    }

    private var componentsLocked: Bool { gui.busy || gui.backup != nil }
    @State private var confirmCapture = false
    @State private var engineExpanded = false
    @State private var driverExpanded = false
    @State private var login = SMAppService.mainApp.status
    @State private var loginError = ""
    @AppStorage("stopOnQuit") private var stopOnQuit = false
    @AppStorage("warnOnQuit") private var warnOnQuit = true

    var body: some View {
        VStack(spacing: 0) {
            if let state = agent.state {
                HStack(spacing: 12) {
                    Image(systemName: state.running ? "play.circle.fill" : "pause.circle.fill")
                        .font(.title).foregroundStyle(state.running ? Color.green : Color.secondary)
                        .accessibilityHidden(true)
                    VStack(alignment: .leading, spacing: 3) {
                        Text(state.status).font(.headline)
                        Text(state.config.isEmpty ? "No config selected" : (state.config as NSString).abbreviatingWithTildeInPath)
                            .foregroundStyle(.secondary).lineLimit(1).truncationMode(.middle).help(state.config)
                    }
                    Spacer()
                    if agent.progress != nil { ProgressView().controlSize(.small) }
                    if state.running { Button("Restart") { agent.send("restart") } }
                    Button(state.control) { agent.send(state.running ? "pause" : "resume") }
                        .buttonStyle(.borderedProminent).disabled(!state.canToggle)
                }
                .padding(20).disabled(agent.progress != nil)
                Picker("Settings", selection: $agent.tab) {
                    Text("General").tag("Onboarding")
                    ForEach(["Devices", "Logs", "Offboarding"], id: \.self) { Text($0) }
                }
                .labelsHidden().pickerStyle(.segmented).padding(.horizontal, 20).padding(.bottom, 12)
                .onChange(of: agent.tab) { _, selection in
                    if selection == "Onboarding" { agent.send("onboarding") }
                    if selection == "Devices" { agent.send("refresh", "tab") }
                    if selection == "Logs" { agent.send("logs", "tab") }
                }
                ScrollViewReader { reader in
                    Form {
                        switch agent.tab {
                        case "Devices": devices(state)
                        case "Logs": logs(state)
                        case "Offboarding": offboarding.disabled(componentsLocked)
                        default: onboarding(state)
                        }
                    }
                    .formStyle(.grouped).disabled(agent.progress != nil)
                    .onChange(of: agent.revealEngineUpdates, initial: true) { _, requested in
                        guard requested else { return }
                        reader.scrollTo("engineUpdates", anchor: .top)
                        agent.revealEngineUpdates = false
                    }
                    .onChange(of: agent.revealMenuUpdates, initial: true) { _, requested in
                        guard requested else { return }
                        reader.scrollTo("menuUpdates", anchor: .top)
                        agent.revealMenuUpdates = false
                    }
                }
            } else {
                Spacer()
                if agent.failure.isEmpty { ProgressView("Checking Kanata…") }
                else { Button("Try Again") { agent.send("refresh") }.disabled(agent.progress != nil) }
                Spacer()
            }
            feedback
        }
        .frame(minWidth: 550, minHeight: 440)
        .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) { _ in
            login = SMAppService.mainApp.status
        }
    }

    @ViewBuilder private var feedback: some View {
        let failed = !agent.failure.isEmpty
        let message = agent.progress ?? (failed ? agent.failure : agent.notice)
        if !message.isEmpty {
            Divider()
            HStack(alignment: .top, spacing: 10) {
                Image(systemName: failed ? "exclamationmark.triangle.fill" : "info.circle")
                    .foregroundStyle(failed ? Color.orange : Color.secondary).accessibilityHidden(true)
                let text = Text(message).frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
                ViewThatFits(in: .vertical) {
                    text.fixedSize(horizontal: false, vertical: true)
                    ScrollView { text }.frame(height: 82)
                }
                .frame(maxHeight: 82).fixedSize(horizontal: false, vertical: true)
                if agent.progress == nil {
                    if failed, let state = agent.state, !state.running, state.helper,
                       agent.failure == state.error, !state.accessAction.isEmpty {
                        Button("Grant Permission…") {
                            agent.send(state.accessAction)
                        }.buttonStyle(.link).fixedSize()
                    }
                    Button("Dismiss", systemImage: "xmark") { agent.dismissMessage() }
                        .labelStyle(.iconOnly).buttonStyle(.plain)
                }
            }.padding(14)
        }
    }

    private func mark(_ complete: Bool?, _ title: String, _ detail: String) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 10) {
            if let complete { completionMark(complete) }
            VStack(alignment: .leading, spacing: 3) {
                Text(title)
                Text(detail).font(.callout).foregroundStyle(.secondary).textSelection(.enabled)
            }
            Spacer()
        }
    }

    private func configRow(_ path: String, selected: Bool, running: Bool) -> some View {
        let label = (path as NSString).abbreviatingWithTildeInPath
        return HStack(spacing: 10) {
            VStack(alignment: .leading, spacing: 2) {
                Text((path as NSString).lastPathComponent).lineLimit(1).truncationMode(.middle)
                if let note = agent.library.notes[path], !note.isEmpty {
                    Text(note).lineLimit(2).help(note)
                }
                Text(label).lineLimit(1).truncationMode(.middle).font(.callout)
                    .foregroundStyle(.secondary).help(path).textSelection(.enabled)
            }
            Spacer(minLength: 6)
            if selected {
                Label("Selected", systemImage: "checkmark").foregroundStyle(.tint)
            } else {
                Button("Use") { agent.send("select", path) }.disabled(running)
                    .accessibilityLabel("Use \(label)")
            }
            Menu {
                Button("Edit Description…") { agent.describe(path) }
                Button("Remove from List") {
                    guard let current = agent.state else { return }
                    agent.library.forget(path, selected: current.config)
                }.disabled(selected)
            } label: { Image(systemName: "ellipsis.circle") }
            .menuStyle(.borderlessButton).menuIndicator(.hidden).fixedSize()
            .accessibilityLabel("Options for \(label)")
        }
    }

    @ViewBuilder private func kanataRelease(_ s: Snapshot) -> some View {
        let update = s.kanataUpdate
        if update.status == "available", let release = update.latest {
            let stage = s.kanataStage
            let ready = stage?.version == release.version && stage?.variant == s.variant
            VStack(alignment: .leading, spacing: 8) {
                HStack {
                    Text("Latest stable: Kanata \(release.version)").font(.headline)
                    Spacer()
                    if let url = URL(string: release.changelog) { Link("Changelog", destination: url) }
                }
                if agent.updates.ignored.contains(release.version) {
                    Text("This version is ignored. Reset ignored versions to offer it again.")
                } else {
                    if let error = update.downloadError {
                        Text(error).textSelection(.enabled)
                    } else if agent.actionableVersion == release.version {
                        stagedActions(s, release: release, ready: ready)
                    }
                    Button("Ignore This Version") { agent.updates.ignored.append(release.version) }
                }
            }
        }
        if !agent.updates.ignored.isEmpty {
            DisclosureGroup("Ignored Versions (\(agent.updates.ignored.count))") {
                ForEach(agent.updates.ignored, id: \.self) { Text($0) }
                Button("Reset Ignored Versions") { agent.updates.ignored.removeAll() }
            }
        }
        if !update.prereleases.isEmpty {
            Text("Prereleases").font(.subheadline.bold())
            ForEach(update.prereleases, id: \.version) { release in
                if let url = URL(string: release.changelog) {
                    Link("View \(release.version) on GitHub", destination: url)
                        .font(.callout)
                        .accessibilityLabel("View Kanata prerelease \(release.version) on GitHub")
                }
            }
        }
    }

    @ViewBuilder private func stagedActions(_ s: Snapshot, release: Snapshot.KanataUpdate.Release, ready: Bool) -> some View {
        Text("Download and test without installing. Installation requires separate confirmation.")
            .font(.callout).foregroundStyle(.secondary)
        HStack {
            Button("Download") { agent.downloadUpdate(release) }.disabled(ready)
            Button("Test Config") { agent.send("testKanata", release.version) }
                .disabled(!ready || s.config.isEmpty)
            if ready {
                Text(s.config.isEmpty ? "Choose a config above." : "\(s.variant) ready")
                    .foregroundStyle(.secondary)
            }
        }
        if ready, let stage = s.kanataStage {
            if stage.config == s.config, let valid = stage.valid {
                Label(valid ? "Last test passed" : "Last test failed. Edit the config and test again.",
                      systemImage: valid ? "checkmark.circle" : "exclamationmark.triangle")
                if !valid && !stage.output.isEmpty {
                    ScrollView {
                        Text(stage.output).font(.system(.caption, design: .monospaced))
                            .frame(maxWidth: .infinity, alignment: .leading).textSelection(.enabled)
                    }.frame(height: 100)
                }
            }
            if !s.installed || !s.helper {
                Text("Select the installed components before updating.")
            } else if s.variant == "cmd_allowed" && s.running {
                Text("Pause Kanata before reviewing your command profile.")
            } else {
                Button("Install Kanata \(stage.version)…") { agent.installStagedKanata(s) }
                    .buttonStyle(.borderedProminent)
            }
        }
    }

    @ViewBuilder private func onboarding(_ s: Snapshot) -> some View {
        Section("Your Config") {
            ForEach(agent.library.paths, id: \.self) { path in
                configRow(path, selected: path == s.config, running: s.running)
            }
            HStack {
                Button("Add Configs…", systemImage: "plus") { agent.chooseFile() }
                Text(s.running ? "Pause Kanata to switch configs." : "Files stay in their original locations.")
                    .font(.callout).foregroundStyle(.secondary)
            }
            if !s.config.isEmpty {
                HStack {
                    Text(s.valid == "yes" ? "Valid with \(s.installedVariant)" : s.valid == "no" ? "Rejected by \(s.installedVariant)" : "Not checked")
                        .help("Check uses the installed Kanata binary, not a pending selection.")
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button("Check") { agent.send("check") }
                    Button("Open Config") { agent.send("openConfig") }
                    Button("Show in Finder") { agent.send("revealConfig") }
                }
            }
        }
        Section("Kanata Components") {
            HStack {
                mark(s.installed && s.helper, "Kanata and virtual keyboard",
                     s.installed ? (s.helper ? "Installed. Kanata remaps your keys using your config." : "Control helper unavailable. Set it up to start and pause Kanata without a password.") :
                     "Selected: Kanata \(s.engine) (\(s.variant)) · Driver \(s.driver)")
                setupButton(s)
            }
            Text("Choose either release first. Kanata keeps the other selection if it’s compatible.")
                .font(.callout).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
            let engine = s.installedEngine.isEmpty ? "" : "\(s.installedEngine) (\(s.installedVariant))"
            component("Kanata engine", installed: engine, isExpanded: $engineExpanded) {
                releasePicker(s, driver: false)
                Picker("Kanata binary", selection: binding(s.variant, "variant")) {
                    Text("Standard").tag("Standard")
                    Text("cmd_allowed").tag("cmd_allowed")
                }
                if s.variant == "cmd_allowed" {
                    Text("Commands can run as root. Use a trusted, self-contained config. Pause to review and install it. Changes require approval again.")
                        .font(.callout).fixedSize(horizontal: false, vertical: true)
                }
            }
            component("Virtual keyboard driver", installed: s.installedDriver, isExpanded: $driverExpanded) {
                releasePicker(s, driver: true)
                HStack {
                    mark(s.extension, "Driver extension", s.extension
                         ? "Enabled. The Karabiner extension creates the virtual keyboard."
                         : "Allow the Karabiner extension in System Settings to create the virtual keyboard.")
                    Button("Extensions…") { agent.send("extensions") }
                }
                HStack {
                    mark(s.driverHelper, "Driver helper", s.driverHelper
                         ? "Running. This background service connects Kanata to the virtual keyboard."
                         : "Not running. Kanata needs this service to send remapped keys to the virtual keyboard.")
                    Button("Refresh") { agent.send("refresh") }
                }
            }
        }
        .disabled(componentsLocked)
        Section {
            if s.running {
                HStack {
                    Text("Pause before changing Kanata’s permissions. Otherwise your keyboard or mouse may stop responding.")
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer()
                    Button("Pause to Edit") { agent.send("pause") }
                }
            }
            permission("Kanata · Input Monitoring", "Reads input from your keyboards.", "input", s)
            permission("Kanata · Accessibility", "Sends remapped keystrokes.", "access", s)
            permission("Kanata GUI · Accessibility", "Optional. Lets the app read permission switches in System Settings.", "manager", s)
            Button("Show kanata in Finder") { agent.send("showFile") }
                .disabled(s.installedEngine.isEmpty)
        } header: {
            Text("Privacy & Security")
        }
        startupAndRecovery(s)
        IconPicker(selection: $agent.icons, paused: !s.running)
        updatesSection(s)
    }

    private func permission(_ title: String, _ detail: String, _ action: String, _ s: Snapshot) -> some View {
        HStack {
            mark(nil, title, detail)
            Button("Grant Permission…") {
                if action == "manager" { agent.showManagerGuide() }
                else { agent.send(action) }
            }
            .accessibilityLabel("Grant permission for \(title)")
            .disabled(action != "manager" && (s.running || !s.helper || s.installedEngine.isEmpty))
        }
    }

    @ViewBuilder private func component<Content: View>(_ title: String, installed: String,
                                                       isExpanded: Binding<Bool>? = nil,
                                                       @ViewBuilder controls: () -> Content) -> some View {
        let heading = LabeledContent(title, value: installed.isEmpty ? "Not detected" : "Installed: \(installed)")
            .font(.headline).accessibilityAddTraits(.isHeader)
        if let isExpanded {
            let content = controls()
            DisclosureGroup(isExpanded: isExpanded) {
                content
            } label: {
                heading.contentShape(Rectangle())
                    .onTapGesture { withAnimation { isExpanded.wrappedValue.toggle() } }
            }
        } else {
            heading
            controls().padding(.leading, 16)
        }
    }

    private func releasePicker(_ s: Snapshot, driver: Bool) -> some View {
        let current = driver ? s.driver : s.engine
        let releases = driver ? s.drivers : s.engines
        let action = driver ? "driver" : "engine"
        let title = driver ? "Driver release" : "Kanata release"
        return Picker(title, selection: Binding(get: { current }, set: { selected in
            if selected.isEmpty { agent.confirmLocal(driver: driver) }
            else if selected != current { agent.send(action, selected) }
        })) {
            ForEach(releases, id: \.self) { tag in
                Text(tag == s.recommended ? "\(tag) (Recommended)" : tag).tag(tag)
            }
            if !releases.contains(current) {
                Text("\(current) (Compatible)").tag(current)
            }
            Divider()
            Text("Load local file…").tag("")
        }
    }

    @ViewBuilder private func setupButton(_ s: Snapshot) -> some View {
        if s.variant == "cmd_allowed" {
            if s.running {
                Button("Pause to Review") { agent.send("pause") }
            } else {
                Button(s.installed ? "Review Profile…" : "Review & Install…") { agent.send("review") }
                    .disabled(!s.selected)
            }
        } else if !s.installed || !s.helper {
            Button(s.installed ? "Set Up Helper…" : "Install…") { agent.confirm(s, removing: false) }
        }
    }

    @ViewBuilder private func devices(_ s: Snapshot) -> some View {
        Section {
            HStack {
                Text("Keyboards").font(.headline)
                Spacer()
                Button("Refresh", systemImage: "arrow.clockwise") { agent.send("refresh") }
            }
            if s.devices.isEmpty {
                Text("No keyboards found. Connect a keyboard, then refresh.").foregroundStyle(.secondary)
            }
            ForEach(s.devices, id: \.name) { device in
                Toggle(isOn: Binding(get: { device.enabled }, set: { _ in agent.send("device", device.name) })) {
                    Text(device.name)
                    Text(device.hashLocked ? "Hash exclusion · see individual interfaces below" : !device.known ? "Selection unknown · managed by config" : (device.connected ? "Connected" : "Disconnected") + (device.overridden ? " · Custom" : (s.config.isEmpty ? "" : " · From config")))
                }
                .toggleStyle(.switch).disabled(s.config.isEmpty || device.hashLocked || !device.known || s.installedEngine.isEmpty)
            }
        } footer: {
            Text(s.config.isEmpty ? "Choose a config in General to change devices." : (s.installedEngine.isEmpty ? "Install Kanata to validate device changes." : "Switches apply by name and restart running Kanata. They don’t edit your config."))
        }
        if s.devices.contains(where: \.overridden) {
            Section {
                HStack {
                    Button("Use Devices from Config") { agent.send("resetDevices") }
                    Spacer()
                    if !s.saveToken.isEmpty {
                        Button("Save Exclusions to Config…") { agent.saveExclusions(s) }
                    }
                }
            } footer: {
                Text(s.saveToken.isEmpty ? "These overrides stay in Kanata GUI. Saving requires a single, editable macOS exclusion list of device names." : "Saving updates only the macOS exclusion list and keeps a backup.")
            }
        }
        Section {
            if !s.listError.isEmpty { Text(s.listError).foregroundStyle(.secondary) }
            if s.native.isEmpty && s.listError.isEmpty {
                Text(s.installedEngine.isEmpty ? "Install Kanata to see its device list." : "Kanata found no devices.").foregroundStyle(.secondary)
            }
            ForEach(Array(s.native.enumerated()), id: \.offset) { _, row in
                let match = s.devices.first { $0.name == row.name }
                VStack(alignment: .leading, spacing: 4) {
                    HStack(alignment: .firstTextBaseline) {
                        Text(row.name).textSelection(.enabled)
                        Spacer()
                        Text(row.virtualDevice ? "Virtual" : !s.selected || match?.known != true ? "Unknown" : match?.blockedHashes.contains(row.hash) == true ? "Excluded by hash" : match?.byName == true ? "Selected" : "Excluded")
                            .foregroundStyle(.secondary).fixedSize()
                    }
                    Text("Hash \(row.hash)   Vendor \(row.vendor)   Product \(row.product)")
                        .font(.system(.callout, design: .monospaced)).foregroundStyle(.secondary)
                        .textSelection(.enabled)
                }
            }
        } header: {
            Text("Kanata --list (\(s.native.count))")
        } footer: {
            Text("Each row is a keyboard interface. Matching product names share one switch. Virtual devices are read-only.")
        }
    }

    private func binding<T>(_ value: T, _ action: String) -> Binding<T> {
        Binding(get: { value }, set: { agent.send(action, String(describing: $0)) })
    }

    private var installedGUIVersion: String {
        if case .relaunchRequired(let version) = gui.phase { return version }
        return gui.installed
    }

    private func updateRow<Details: View>(_ component: UpdateComponent, _ title: String,
                                         installed: String, automatic: Binding<Bool>,
                                         @ViewBuilder details: () -> Details) -> some View {
        let result = checks.results[component] ?? .idle
        return VStack(alignment: .leading, spacing: 8) {
            LabeledContent(title, value: installed.isEmpty ? "Not detected" : "Installed: \(installed)")
                .font(.headline).accessibilityAddTraits(.isHeader)
            HStack {
                Toggle("Automatically check for updates", isOn: automatic)
                    .toggleStyle(.checkbox)
                    .accessibilityLabel("Automatically check for \(title) updates")
                Spacer()
                Button("Check for Updates") { checks.check(component) }
                    .accessibilityLabel("Check for Updates to \(title)")
                    .disabled(result == .checking || (component == .gui && componentsLocked))
            }
            if component != .gui {
                switch result {
                case .checking: ProgressView("Checking for \(title) updates…").controlSize(.small)
                case .current: Text("\(title) is up to date.")
                case .failed(let message):
                    Text("Couldn’t check \(title): \(message)").foregroundStyle(.red).textSelection(.enabled)
                        .fixedSize(horizontal: false, vertical: true)
                case .idle, .available: EmptyView()
                }
            }
            details()
        }.padding(.vertical, 4)
    }

    private func updatesSection(_ s: Snapshot) -> some View {
        Section("Updates") {
            if let summary = checks.menuSummary {
                Text(summary).fixedSize(horizontal: false, vertical: true).id("menuUpdates")
                    .onChange(of: [agent.updates.guiAutomatic, s.kanataUpdate.enabled, agent.updates.driverAutomatic]) {
                        checks.clearMenuSummary()
                    }
            }
            updateRow(.gui, "Kanata GUI", installed: installedGUIVersion, automatic: $agent.updates.guiAutomatic) {
                guiStatus.font(.callout).fixedSize(horizontal: false, vertical: true)
                    .accessibilityIdentifier("guiUpdateStatus")
                HStack {
                    guiAction.accessibilityIdentifier("guiUpdateAction")
                    Spacer()
                    Link("All Versions", destination: URL(string: "https://github.com/plasmadice/kanata-gui/releases")!)
                }
            }
            updateRow(.engine, "Kanata engine", installed: s.installedEngine,
                      automatic: binding(s.kanataUpdate.enabled, "updateChecks")) {
                if checks.results[.engine] != .checking { kanataRelease(s).disabled(componentsLocked) }
            }.id("engineUpdates")
            updateRow(.driver, "Virtual keyboard driver", installed: s.driverUpdate.installed,
                      automatic: $agent.updates.driverAutomatic) {
                if case .available(let version) = checks.results[.driver], s.driverUpdate.available == version {
                    Text("Compatible driver \(version) is available.")
                    Button("Update Driver…") { agent.send("planDriverUpdate", version) }
                        .disabled(componentsLocked)
                    Text("Setup also reinstalls the selected engine and helper. Review before applying.")
                        .font(.callout).foregroundStyle(.secondary)
                }
                if checks.results[.driver] != .checking, !s.driverUpdate.notice.isEmpty {
                    Text(s.driverUpdate.notice).font(.callout).fixedSize(horizontal: false, vertical: true)
                }
            }
            Button("Check for All Updates") { checks.checkAll() }
                .disabled(componentsLocked || checks.results.values.contains(.checking))
                .help("Checks all three components, even when automatic checks are off.")
        }
    }

    @ViewBuilder private var guiStatus: some View {
        switch gui.phase {
        case .idle: Text("Checks for stable app releases only. The Kanata engine and driver are separate.").foregroundStyle(.secondary)
        case .checking: Text("Checking for Kanata GUI updates…")
        case .current: Text("Kanata GUI is up to date.")
        case .available(let version): Text("Kanata GUI \(version) is available.")
        case .downloading: Text("Downloading and verifying Kanata GUI…")
        case .installing: Text("Installing Kanata GUI… Keep the app open.")
        case .relaunchRequired:
            Text("Still running \(gui.installed). Relaunch to use the new version.")
            if let backup = gui.backup {
                Text("Previous app: \(backup.path)").foregroundStyle(.secondary).textSelection(.enabled)
            }
        case .failed(let message):
            Text("Kanata GUI update failed: \(message)").foregroundStyle(.red).textSelection(.enabled)
        }
    }

    @ViewBuilder private var guiAction: some View {
        switch gui.phase {
        case .available(let version):
            Button("Download and Install…") { gui.install() }
                .accessibilityLabel("Download and Install Kanata GUI \(version)")
        case .relaunchRequired:
            Button("Relaunch Kanata GUI") { gui.relaunch() }
        case .checking, .downloading, .installing:
            ProgressView().controlSize(.small).accessibilityLabel("Kanata GUI update in progress")
        case .idle, .current, .failed: EmptyView()
        }
    }

    @ViewBuilder private func startupAndRecovery(_ s: Snapshot) -> some View {
        Section("Startup") {
            Toggle("Open Kanata GUI at login", isOn: Binding(get: { login == .enabled }, set: setLogin))
            if login == .requiresApproval {
                Button("Allow Kanata in Login Items…") { SMAppService.openSystemSettingsLoginItems() }
            }
            if !loginError.isEmpty { Text(loginError).foregroundStyle(.red).textSelection(.enabled) }
            Toggle("Auto start Kanata when this app opens", isOn: binding(s.autoStart, "autoStart"))
            Toggle(isOn: $stopOnQuit) {
                Text("Stop Kanata when this app quits")
                Text("Closing Settings alone won’t stop remapping.")
            }
            if stopOnQuit {
                Toggle("Warn before stopping Kanata on quit", isOn: $warnOnQuit)
                    .padding(.leading, 20)
            }
        }
        Section {
            Toggle(isOn: binding(s.watch, "watch")) {
                Text("Watch for keyboard changes")
                Text("Restart Kanata when a keyboard connects or disconnects, or when your Mac wakes.")
            }
            if s.installedVariant == "cmd_allowed" {
                Text("For cmd_allowed, pause and approve config changes in General → Kanata Components.")
            } else {
                Toggle(isOn: binding(s.reload, "reload")) {
                    Text("Reload config when the file changes")
                    Text("Check saved changes and restart Kanata only if the new config is valid.")
                }
            }
            Picker("Check every", selection: binding(s.interval, "interval")) {
                ForEach(Set([5, 10, 15, 30, 45, 60, s.interval]).sorted(), id: \.self) { seconds in
                    Text("\(seconds) seconds").tag(seconds)
                }
            }.pickerStyle(.menu)
        } header: {
            Text("Auto restart")
        } footer: {
            Text("The interval applies to both checks. Restarting briefly interrupts remapping. If you pause Kanata, it stays paused.")
        }
    }

    private func setLogin(_ enabled: Bool) {
        let service = SMAppService.mainApp
        loginError = ""
        do {
            if enabled { try service.register() } else { try service.unregister() }
        } catch { loginError = error.localizedDescription }
        login = service.status
    }

    @ViewBuilder private func logs(_ state: Snapshot) -> some View {
        let text = state.report + "\n\nManager · this session, newest first\n" + state.logs.joined(separator: "\n")
        Section {
            HStack {
                Button("Refresh", systemImage: "arrow.clockwise") { agent.send("logs") }
                Button("Copy Logs", systemImage: "doc.on.doc") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(text, forType: .string)
                }
                Spacer()
                if !state.capture && state.helper {
                    Button("Enable Engine Errors…") { confirmCapture = true }
                        .disabled(state.running)
                        .alert("Capture Kanata errors?", isPresented: $confirmCapture) {
                            Button("Cancel", role: .cancel) {}
                            Button("Enable") { agent.send("capture") }
                        } message: {
                            Text("This updates only the paused engine job. macOS will ask for administrator approval once. Error output may include config paths or excerpts. No key tracing is enabled.")
                        }
                }
            }
            if !state.capture && state.running { Text("Pause to enable native engine errors.").foregroundStyle(.secondary) }
            Text(text).font(.system(.callout, design: .monospaced)).textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true).frame(maxWidth: .infinity, alignment: .leading)
        } header: { Text("Service status & diagnostics") }
    }

    private var offboarding: some View {
        Section("Remove Kanata components") {
            Text("To stop remapping temporarily, choose Pause. Removing components requires administrator approval. Your config file won’t be deleted.")
            Button("Remove Components…", role: .destructive) {
                if let state = agent.state { agent.confirm(state, removing: true) }
            }
        }
    }
}