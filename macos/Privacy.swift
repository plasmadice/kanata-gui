import AppKit
import ApplicationServices

enum Pane: Int32 {
    case input = 1, access = 2

    init?(title: String) {
        switch title {
        case "Input Monitoring": self = .input
        case "Accessibility", "Device Control and Data Access": self = .access
        default: return nil
        }
    }

    @discardableResult
    func open() -> Bool {
        let key = self == .input ? "ListenEvent" : "Accessibility"
        let url = "x-apple.systempreferences:com.apple.preference.security?Privacy_\(key)"
        let process = Process()
        process.executableURL = URL(fileURLWithPath: "/usr/bin/open")
        process.arguments = [url]
        do { try process.run(); return true } catch { return false }
    }

    // Low pairs: unknown, on, off, suspect. Bits 4/5 distinguish an empty pane from a hidden one.
    func bits(_ rows: [(String, Int?, URL?)]) -> Int32 {
        let engines = rows.filter { $0.0.lowercased() == "kanata" }
        let managers = rows.filter { ["kanata gui", "kanatagui", "kanata-gui"].contains(($0.0.lowercased() as NSString).deletingPathExtension) }
        let engine = URL(fileURLWithPath: "/Library/KanataGUI/kanata")
        var result: Int32 = self == .input ? 16 : 32
        if self == .access && (managers.count > 1 || managers.contains(where: { row in
            guard let url = row.2 else { return false }
            return url.standardizedFileURL.path != Bundle.main.bundleURL.standardizedFileURL.path
        })) { result |= 64 }
        let shift = self == .input ? 0 : 2
        if engines.count > 1 || engines.contains(where: { $0.2.map { $0.standardizedFileURL.path != engine.path } ?? false }) {
            return result | (3 << shift)
        }
        guard let value = engines.first?.1, value == 0 || value == 1 else { return result }
        // An unqualified name can update the checklist but must never interrupt typing.
        if value == 0, engines.first?.2?.standardizedFileURL.path == engine.path {
            result |= self == .input ? 256 : 512
        }
        return result | ((value == 1 ? 1 : 2) << shift)
    }
}

// AX trust belongs to this manager. Only a unique Settings row is evidence about kanata.
private func visible() -> Int32 {
    guard let app = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.systempreferences").first else { return 0 }
    let deadline = ContinuousClock.now + .milliseconds(450)
    var failed = false
    func attribute(_ element: AXUIElement, _ key: String) -> CFTypeRef? {
        guard !failed, ContinuousClock.now < deadline,
              AXUIElementSetMessagingTimeout(element, 0.1) == .success else { return nil }
        var value: CFTypeRef?
        switch AXUIElementCopyAttributeValue(element, key as CFString, &value) {
        case .success: return value
        case .attributeUnsupported, .noValue: return nil
        default: failed = true; return nil
        }
    }

    let settings = AXUIElementCreateApplication(app.processIdentifier)
    guard let main = attribute(settings, kAXMainWindowAttribute), CFGetTypeID(main) == AXUIElementGetTypeID() else { return 0 }
    let window = main as! AXUIElement
    guard let title = attribute(window, kAXTitleAttribute) as? String,
          let pane = Pane(title: title) else { return 0 }

    func fileURL(_ node: AXUIElement) -> URL? {
        guard let url = attribute(node, kAXURLAttribute) as? URL, url.isFileURL else { return nil }
        return url
    }
    var rows: [(String, Int?, URL?)] = []
    var remaining = 650
    func read(_ node: AXUIElement, depth: Int) -> Bool {
        remaining -= 1
        guard remaining >= 0, depth <= 19, let role = attribute(node, kAXRoleAttribute) as? String else { return false }
        if role == "AXToolbar" || role == "AXColumn" { return true }
        let children = attribute(node, kAXChildrenAttribute) as? [AXUIElement] ?? []
        if role == "AXCell" {
            var name: String?
            var value: Int?
            var label: AXUIElement?
            for child in children {
                switch attribute(child, kAXRoleAttribute) as? String {
                case "AXStaticText":
                    if let text = attribute(child, kAXValueAttribute) as? String,
                       name == nil || text.lowercased().hasPrefix("kanata") {
                        name = text; label = child
                    }
                case "AXCheckBox", "AXSwitch": value = attribute(child, kAXValueAttribute) as? Int
                default: break
                }
            }
            if let name, name.lowercased().hasPrefix("kanata") {
                rows.append((name, value, fileURL(node) ?? label.flatMap(fileURL)))
            }
            return true
        }
        return children.allSatisfy { read($0, depth: depth + 1) }
    }
    guard read(window, depth: 0), !failed, attribute(window, kAXTitleAttribute) as? String == title else { return 0 }
    return pane.bits(rows)
}

@_cdecl("kg_privacy_status")
public func kg_privacy_status() -> Int32 {
    inspectGrants(trusted: { AXIsProcessTrusted() }, read: visible)
}

func inspectGrants(trusted: () -> Bool, read: () -> Int32) -> Int32 {
    guard trusted() else { return 0 }
    let bits = read()
    return trusted() ? bits | 128 : 0
}

@_cdecl("kg_show_privacy")
public func kg_show_privacy(_ which: Int32) {
    guard let pane = Pane(rawValue: which) else { return }
    pane.open()
}
// Best effort, live only. Never replay old decisions or infer denial from a missing row.
@MainActor final class PermissionWatch {
    private var stream: Process?
    private var retryAfter = Date.distantPast
    nonisolated static func loss(_ message: String) -> String? {
        for (service, action) in [("kTCCServiceListenEvent", "input"), ("kTCCServiceAccessibility", "access")] {
            if message.hasPrefix("Publishing <TCCDEvent: type=Delete, service=\(service), identifier_type=Path, identifier=/Library/KanataGUI/kanata>") ||
                message.hasPrefix("Update Access Record: \(service) for /Library/KanataGUI/kanata to Denied (") {
                return action
            }
        }
        return nil
    }
    nonisolated static func event(_ data: Data) -> String? {
        guard let json = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
              json["subsystem"] as? String == "com.apple.TCC",
              json["processImagePath"] as? String == "/System/Library/PrivateFrameworks/TCC.framework/Support/tccd",
              let message = json["eventMessage"] as? String else { return nil }
        return loss(message)
    }
    func stop() {
        if let child = stream, child.isRunning { child.terminate() }
        stream = nil
    }
    func monitor(running: Bool, onLoss: @escaping (String) -> Void) {
        guard running else { stop(); return }
        guard stream == nil, Date() >= retryAfter else { return }
        let child = Process(), pipe = Pipe()
        child.executableURL = URL(fileURLWithPath: "/usr/bin/log")
        child.arguments = ["stream", "--timeout", "1h", "--style", "ndjson", "--level", "info", "--predicate",
                           #"process == "tccd" AND eventMessage CONTAINS "/Library/KanataGUI/kanata" AND (eventMessage CONTAINS "kTCCServiceAccessibility" OR eventMessage CONTAINS "kTCCServiceListenEvent") AND (eventMessage CONTAINS "type=Delete," OR eventMessage CONTAINS " to Denied ")"#]
        child.standardOutput = pipe
        child.standardError = FileHandle.nullDevice
        child.standardInput = FileHandle.nullDevice
        do { try child.run() } catch { retryAfter = Date().addingTimeInterval(60); return }
        let started = Date()
        stream = child
        Task { [weak self] in
            defer { if self?.stream === child { self?.stop() } }
            do {
                for try await line in pipe.fileHandleForReading.bytes.lines {
                    guard self?.stream === child else { break }
                    if let action = PermissionWatch.event(Data(line.utf8)) {
                        onLoss(action)
                        return
                    }
                }
                if self?.stream === child && Date().timeIntervalSince(started) < 30 { self?.retryAfter = Date().addingTimeInterval(60) }
            } catch { if self?.stream === child { self?.retryAfter = Date().addingTimeInterval(60) } }
        }
    }
}