import AppKit

@main struct PrivacyChecks {
    @MainActor static func main() {
        if CommandLine.arguments.contains("--replay") {
            var grants = Set<String>()
            while let line = readLine() {
                if let name = PermissionWatch.event(Data(line.utf8)) { grants.insert(name) }
            }
            print("Recognized grants in filtered records:", grants.sorted())
            return
        }
        let deleted = "Publishing <TCCDEvent: type=Delete, service=kTCCServiceListenEvent, identifier_type=Path, identifier=/Library/KanataGUI/kanata> to 0 subscribers: {"
        let denied = "Update Access Record: kTCCServiceAccessibility for /Library/KanataGUI/kanata to Denied (System Set)"
        precondition(PermissionWatch.loss(deleted) == "input")
        precondition(PermissionWatch.loss(denied) == "access")
        for ignored in [deleted.replacingOccurrences(of: "Delete", with: "Modify"),
                        deleted.replacingOccurrences(of: "ListenEvent", with: "Camera"),
                        denied.replacingOccurrences(of: "Denied", with: "Allowed"),
                        denied.replacingOccurrences(of: "kanata ", with: "kanata-old "),
                        deleted.replacingOccurrences(of: "/Library/KanataGUI/kanata", with: "dev.kanata-gui.app")] {
            precondition(PermissionWatch.loss(ignored) == nil)
        }
        var record = ["subsystem":"com.apple.TCC", "processImagePath":"/System/Library/PrivateFrameworks/TCC.framework/Support/tccd", "eventMessage":denied]
        precondition(PermissionWatch.event(try! JSONEncoder().encode(record)) == "access")
        record["processImagePath"] = "/another/tccd"
        precondition(PermissionWatch.event(try! JSONEncoder().encode(record)) == nil)
        precondition(PermissionWatch.event(Data()) == nil)
        print("PASS: engine-only denial and deletion filter")
        let exact = URL(fileURLWithPath: "/Library/KanataGUI/kanata")
        precondition(Pane.input.bits([("kanata",0,exact)]) & 256 != 0)
        precondition(Pane.access.bits([("kanata",0,exact)]) & 512 != 0)
        precondition(Pane.input.bits([("kanata",0,nil)]) & 256 == 0)
        precondition(Pane.input.bits([("kanata",0,exact),("kanata",1,nil)]) & 256 == 0)
        precondition(inspectGrants(trusted: { false }, read: { fatalError() }) == 0)
        precondition(inspectGrants(trusted: { true }, read: { 0 }) == 128)
        precondition(inspectGrants(trusted: { true }, read: { 17 }) == 145)
        var trusted = true
        let interrupted = inspectGrants(trusted: { trusted }, read: { trusted = false; return 36 })
        precondition(interrupted == 0)
        print("PASS: passive inspection, hidden pane, lost trust and exact disabled path")
        let engine = URL(fileURLWithPath: "/Library/KanataGUI/kanata")
        let old = URL(fileURLWithPath: "/Library/Previous/kanata")
        let manager = Bundle.main.bundleURL
        let input = Pane.input.bits([("kanata", 1, engine)])
        let access = Pane.access.bits([("kanata", 1, nil), ("Kanata GUI", 1, manager)])
        precondition(input == 17 && access == 36)
        precondition(Pane.input.bits([("kanata", 1, old)]) == 19)
        precondition(Pane.access.bits([("kanata", 0, nil)]) == 40)
        precondition(Pane.access.bits([("kanata", 1, nil), ("Kanata", 1, nil)]) == 44)
        precondition(Pane.access.bits([("Kanata GUI", 1, old)]) == 96)
        precondition(Pane.access.bits([("Kanata GUI", 1, nil), ("kanata-gui.app", 1, nil)]) == 96)
        precondition(Pane.input.bits([("kanata", nil, nil)]) == 16)
        precondition(Pane.access.bits([("notkanata", 1, nil)]) == 32)
        _ = NSApplication.shared
        let size = NSSize(width: 280, height: 240)
        let area = NSRect(x: -1440, y: -100, width: 1440, height: 900)
        let window = NSRect(x: -1310, y: 200, width: 800, height: 620)
        let rightSide = PermissionPanel.origin(beside: window, size: size, in: area)!
        precondition(rightSide.x > window.maxX && area.contains(NSRect(origin: rightSide, size: size)))
        let moved = window.offsetBy(dx: 400, dy: -550)
        let leftSide = PermissionPanel.origin(beside: moved, size: size, in: area)!
        precondition(leftSide.x + size.width < moved.minX && area.contains(NSRect(origin: leftSide, size: size)))
        precondition(PermissionPanel.origin(beside: area, size: size, in: area) == nil)
        print("PASS: right, left, offset display, clamping and floating fallback")
        let panel = PermissionPanel()
        for (file, title, right, wrong) in [(engine, "Input Monitoring", input, access),
                                             (engine, "Accessibility", access, input),
                                             (manager, "Accessibility", 128, access)] {
            panel.present(file: file, pane: title)
            precondition(panel.update(wrong) == nil)
            precondition(panel.visible)
            precondition(panel.update(0) == nil)
            precondition(panel.visible)
            precondition(panel.update(44) == nil)
            let disabled: Int32 = title == "Input Monitoring" ? 18 | 256 : 40 | 512
            precondition(panel.update(disabled) == nil)
            let guide = NSApp.windows.compactMap { $0 as? NSPanel }.first { $0.isVisible && $0.title == title }
            precondition(guide?.subtitle == (file == manager ? "" : "Switch is off"))
            precondition(panel.update(0) == nil && guide?.subtitle == "")
            precondition(panel.visible)
            let expected = file == manager ? "Kanata GUI" : "Kanata"
            precondition(panel.update(right) == "\(title) is on for \(expected).")
            precondition(panel.update(right) == nil)
            precondition(!panel.visible)
        }
        print("PASS: stale paths, duplicate identities, missing and disabled switches, three target-specific dismissals")
    }
}