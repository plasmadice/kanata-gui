import Foundation

@main struct ConfigTests {
    static func main() throws {
        let suite = "dev.kanata-gui.fixture." + UUID().uuidString
        let store = UserDefaults(suiteName: suite)!
        defer { store.removePersistentDomain(forName: suite) }
        let a = "/one/layout.kbd", b = "/two/layout.kbd"
        var list = ConfigLibrary(store)
        precondition(list.paths.isEmpty)
        list.add([a]) // existing selection from settings.json
        list.describe(a, "  Laptop  ")
        list.add([a, b, ""])
        precondition(list.paths == [a, b] && list.notes[a] == "Laptop" && list.notes[b] == "")
        list.describe(b, "Office")
        list = ConfigLibrary(store)
        precondition(list.notes[b] == "Office" && list.notes[a] == "Laptop")
        list.forget(a, selected: a)
        precondition(list.notes[a] != nil)
        list.forget(b, selected: a)
        list.describe(b, "stale edit")
        list.describe(a, "  ")
        precondition(ConfigLibrary(store).notes == [a: ""])
        list.reset()
        precondition(ConfigLibrary(store).paths.isEmpty)
        print("PASS: legacy selection, duplicate names, descriptions, forget, relaunch, reset")
    }
}
