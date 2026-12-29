import AppKit
import UserNotifications

@main struct UpdateTests {
    @MainActor static func main() {
        let suite = "dev.kanata-gui.updates-test.\(UUID().uuidString)"
        let store = UserDefaults(suiteName: suite)!
        defer { store.removePersistentDomain(forName: suite) }
        func reload() -> UpdatePreferences { UpdatePreferences(UserDefaults(suiteName: suite)!) }
        var prefs = reload()
        precondition(!prefs.guiAutomatic && !prefs.driverAutomatic)
        prefs.guiAutomatic = true
        precondition(reload().guiAutomatic && !reload().driverAutomatic)
        prefs.driverAutomatic = true
        prefs.guiAutomatic = false
        precondition(!reload().guiAutomatic && reload().driverAutomatic)
        prefs.reset()
        precondition(!reload().guiAutomatic && !reload().driverAutomatic)
        print("PASS: manual-only defaults, independent persistence and removal")
        var starts: [UpdateComponent] = []
        let checks = UpdateCoordinator { starts.append($0) }
        checks.schedule(prefs, now: 0)
        precondition(starts.isEmpty)
        prefs.driverAutomatic = true
        checks.schedule(prefs, now: 1)
        checks.schedule(prefs, now: 2)
        precondition(starts == [.driver])
        checks.report(.driver, .failed("offline"), now: 2)
        prefs.guiAutomatic = true
        checks.schedule(prefs, now: 3)
        checks.report(.gui, .current, now: 4)
        checks.schedule(prefs, now: 901)
        precondition(starts == [.driver, .gui])
        checks.schedule(prefs, now: 902)
        precondition(starts == [.driver, .gui, .driver])
        checks.report(.driver, .available("9"), now: 903)
        prefs.driverAutomatic = false
        checks.schedule(prefs, now: 30000)
        precondition(starts == [.driver, .gui, .driver, .gui])
        checks.report(.gui, .current, now: 30001)
        prefs.reset()
        for component in UpdateComponent.allCases {
            checks.check(component)
            precondition(starts.last == component && checks.results[component] == .checking)
        }
        checks.checkAll()
        precondition(starts.count == 7)
        print("PASS: independent clocks, retry, manual bypass and coalescing")
        for mask in 0..<8 {
            prefs.guiAutomatic = mask & 1 != 0
            prefs.driverAutomatic = mask & 4 != 0
            var launched: [UpdateComponent] = []
            let menu = UpdateCoordinator { launched.append($0) }
            menu.report(.driver, .available("stale"))
            menu.checkEnabled(prefs, engine: mask & 2 != 0)
            let expected = UpdateComponent.allCases.enumerated().compactMap {
                mask & (1 << $0.offset) != 0 ? $0.element : nil
            }
            precondition(launched == expected)
            precondition(menu.menuSummary?.contains("stale") == false)
            if expected.isEmpty {
                precondition(menu.menuSummary?.contains("No components") == true)
            } else {
                precondition(menu.menuSummary?.contains("Checking") == true)
                for component in expected { menu.report(component, .current) }
                precondition(menu.menuSummary?.contains("up to date") == true)
            }
        }
        print("PASS: menu checks only enabled rows, all eight combinations, empty and current feedback")
        var mixed: UpdateCoordinator!
        mixed = UpdateCoordinator { component in
            switch component {
            case .gui: mixed.report(.gui, .failed("offline"))
            case .engine: mixed.report(.engine, .available("1.13.0"))
            case .driver: mixed.report(.driver, .current)
            }
        }
        mixed.checkEnabled(prefs, engine: true)
        let summary = mixed.menuSummary ?? ""
        precondition(summary.contains("Kanata GUI: check failed") && summary.contains("offline"))
        precondition(summary.contains("Kanata engine: 1.13.0 available"))
        precondition(summary.contains("Virtual keyboard driver: up to date"))
        print("PASS: synchronous failure does not suppress later offers or current results")
        let version = "1.13.0"
        precondition(prefs.offer(version) == version)
        prefs.ignored.append(version)
        prefs = reload()
        precondition(prefs.ignored == [version] && prefs.offer(version) == nil)
        precondition(prefs.offer("1.14.0") == "1.14.0")
        prefs.ignored.append("1.14.0")
        precondition(reload().ignored == [version, "1.14.0"])
        prefs.ignored.removeAll()
        precondition(reload().ignored.isEmpty && reload().offer(version) == version)
        precondition(reload().offer(nil) == nil)
        print("PASS: ignore, later release, reset and reload")

        let request = prefs.notification(for: version)!
        precondition(request.content.title.contains(version) && request.trigger == nil)
        precondition(request.content.body.contains("General → Updates"), "Wrong update destination")
        prefs.didNotify(version)
        prefs = reload()
        precondition(prefs.notification(for: version) == nil)
        prefs.ignored.append("1.14.0")
        precondition(reload().notification(for: "1.14.0") == nil)
        prefs.ignored.removeAll()
        precondition(reload().notification(for: "1.14.0") != nil)
        precondition(reload().notification(for: version) == nil)
        prefs.reset()
        precondition(reload().notification(for: version) != nil)
        print("PASS: notification content, deduplication, offboarding")

        let base = NSImage(size: NSSize(width: 20, height: 20), flipped: false) { rect in
            NSColor.black.setFill()
            rect.fill()
            return true
        }
        let before = base.tiffRepresentation!
        let marked = base.withUpdateDot()
        let pixels = NSBitmapImageRep(data: marked.tiffRepresentation!)!
        precondition(marked.size == base.size && base.tiffRepresentation == before)
        let inset = pixels.pixelsWide / 5
        precondition(pixels.colorAt(x: inset, y: inset)!.redComponent > 0.5)
        let pause = pixels.pixelsWide - inset
        precondition(pixels.colorAt(x: pause, y: pause)!.redComponent == 0)
        print("PASS: update dot, pause corner and unmodified original")
    }
}
