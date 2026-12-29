import AppKit
import UserNotifications

enum UpdateComponent: CaseIterable { case gui, engine, driver }
enum UpdateResult: Equatable {
    case idle, checking, current, available(String), failed(String)
}

/// Start adapters must return immediately and report each outcome on the main actor.
/// The real offer (including download identity) remains with its original service.
@MainActor final class UpdateCoordinator: ObservableObject {
    @Published private(set) var results: [UpdateComponent: UpdateResult] = [:]
    private var due: [UpdateComponent: TimeInterval] = [:]
    private let start: (UpdateComponent) -> Void

    init(start: @escaping (UpdateComponent) -> Void) { self.start = start }

    func check(_ component: UpdateComponent) {
        guard results[component] != .checking else { return }
        results[component] = .checking
        start(component)
    }

    @Published private var menuComponents: [UpdateComponent]?

    func clearMenuSummary() { menuComponents = nil }

    func checkEnabled(_ prefs: UpdatePreferences, engine: Bool) {
        let enabled = UpdateComponent.allCases.filter { component in
            switch component {
            case .gui: return prefs.guiAutomatic
            case .engine: return engine
            case .driver: return prefs.driverAutomatic
            }
        }
        menuComponents = enabled
        for component in enabled { check(component) }
    }

    var menuSummary: String? {
        guard let menuComponents else { return nil }
        guard !menuComponents.isEmpty else {
            return "No components enabled. Turn on automatic checks below or choose Check for All Updates."
        }
        return menuComponents.map { component in
            let name: String
            switch component {
            case .gui: name = "Kanata GUI"
            case .engine: name = "Kanata engine"
            case .driver: name = "Virtual keyboard driver"
            }
            switch results[component] ?? .idle {
            case .checking: return "\(name): Checking…"
            case .current: return "\(name): up to date"
            case .idle: return "\(name): not checked"
            case .available(let version): return "\(name): \(version) available"
            case .failed(let reason): return "\(name): check failed — \(reason)"
            }
        }.joined(separator: "\n")
    }

    func checkAll() {
        for component in UpdateComponent.allCases { check(component) }
    }

    func report(_ component: UpdateComponent, _ result: UpdateResult,
                now: TimeInterval = ProcessInfo.processInfo.systemUptime) {
        if component != .engine {
            if case .failed = result { due[component] = now + 15 * 60 }
            else { due[component] = now + 6 * 3600 }
        }
        if results[component] != result { results[component] = result }
    }

    // The Rust tick owns engine cadence, cancellation and the legacy update_checks key.
    func schedule(_ prefs: UpdatePreferences, now: TimeInterval = ProcessInfo.processInfo.systemUptime) {
        if prefs.guiAutomatic && now >= due[.gui, default: 0] { check(.gui) }
        if prefs.driverAutomatic && now >= due[.driver, default: 0] { check(.driver) }
    }
}

struct UpdatePreferences {
    private let store: UserDefaults
    private static let key = "IgnoredKanataVersions"
    // Both were manual-only before these keys existed. Engine stays in settings.json.
    var guiAutomatic: Bool {
        didSet { store.set(guiAutomatic, forKey: "GUIAutomaticChecks") }
    }
    var driverAutomatic: Bool {
        didSet { store.set(driverAutomatic, forKey: "DriverAutomaticChecks") }
    }
    var ignored: [String] {
        didSet { store.set(ignored, forKey: Self.key) }
    }

    init(_ store: UserDefaults = .standard) {
        self.store = store
        guiAutomatic = store.bool(forKey: "GUIAutomaticChecks")
        driverAutomatic = store.bool(forKey: "DriverAutomaticChecks")
        ignored = store.stringArray(forKey: Self.key) ?? []
    }

    func offer(_ version: String?) -> String? {
        guard let version, !ignored.contains(version) else { return nil }
        return version
    }

    static let notificationID = "kanata.stable-update"
    private static let notified = "LastNotifiedKanataVersion"

    func notification(for version: String) -> UNNotificationRequest? {
        guard offer(version) != nil, store.string(forKey: Self.notified) != version else { return nil }
        let content = UNMutableNotificationContent()
        content.title = "Kanata \(version) is available"
        content.body = "Review this stable release in General → Updates."
        return UNNotificationRequest(identifier: Self.notificationID, content: content, trigger: nil)
    }

    func didNotify(_ version: String) { store.set(version, forKey: Self.notified) }

    mutating func reset() {
        guiAutomatic = false
        driverAutomatic = false
        store.removeObject(forKey: "GUIAutomaticChecks")
        store.removeObject(forKey: "DriverAutomaticChecks")
        ignored = []
        store.removeObject(forKey: Self.key)
        store.removeObject(forKey: Self.notified)
    }
}

extension NSImage {
    func withUpdateDot() -> NSImage {
        NSImage(size: size, flipped: false) { rect in
            self.draw(in: rect)
            let dot = NSRect(x: 0, y: rect.maxY - 9, width: 9, height: 9)
            NSColor.white.setFill()
            NSBezierPath(ovalIn: dot).fill()
            NSColor.systemRed.setFill()
            NSBezierPath(ovalIn: dot.insetBy(dx: 1, dy: 1)).fill()
            return true
        }
    }
}
