import AppKit
import UserNotifications

struct UpdatePreferences {
    private let store: UserDefaults
    private static let key = "IgnoredKanataVersions"
    var ignored: [String] {
        didSet { store.set(ignored, forKey: Self.key) }
    }

    init(_ store: UserDefaults = .standard) {
        self.store = store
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
        content.body = "Review this stable release in General → Kanata Components."
        return UNNotificationRequest(identifier: Self.notificationID, content: content, trigger: nil)
    }

    func didNotify(_ version: String) { store.set(version, forKey: Self.notified) }

    mutating func reset() {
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
