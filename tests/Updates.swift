import AppKit
import UserNotifications

@main struct UpdateTests {
    static func main() {
        let suite = "dev.kanata-gui.updates-test.\(UUID().uuidString)"
        let store = UserDefaults(suiteName: suite)!
        defer { store.removePersistentDomain(forName: suite) }
        func reload() -> UpdatePreferences { UpdatePreferences(UserDefaults(suiteName: suite)!) }
        var prefs = reload()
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
        precondition(request.content.body.contains("General → Kanata Components"), "Wrong update destination")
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
