import AppKit

@main struct IconTests {
    static func main() throws {
        let location = URL(fileURLWithPath: CommandLine.arguments[1],isDirectory:true)
        let suite = "dev.kanata-gui.icon-test.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName:suite)!
        defer { defaults.removePersistentDomain(forName:suite) }
        let original = IconSelection.load(defaults)
        precondition(original.app == .sakura && original.dock == .sakura)
        defaults.set(["design":"Pixel","target":"Menu bar"], forKey:"IconSelection")
        precondition(IconSelection.load(defaults) == IconSelection(app:.pixel,dock:.sakura))
        var fingerprints = Set<Data>()
        for design in Keycap.allCases {
            for paused in [false,true] {
                let art = NSImage(contentsOf:location.appendingPathComponent(design.resource(paused: paused)+".icns"))!
                let sizes = Set(art.representations.map(\.pixelsWide))
                precondition(sizes.isSuperset(of:[16,32,128,256,512,1024]))
                fingerprints.insert(art.tiffRepresentation!)
            }
            for dock in Keycap.allCases {
                let choice = IconSelection(app:design,dock:dock)
                choice.save(defaults)
                precondition(IconSelection.load(defaults) == choice)
            }
        }
        precondition(fingerprints.count == 8)
        IconSelection.reset(defaults)
        precondition(IconSelection.load(defaults) == original)
        print("PASS: eight distinct icon sets, sizes, 16 placements, migration, persistence and reset")
    }
}
