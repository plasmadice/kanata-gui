import SwiftUI
import AppKit

// Keep names stable across updates. A removed design falls back to the bundled icon.
enum Keycap: String, CaseIterable {
    case sakura = "Sakura", ink = "Ink", pearl = "Pearl", pixel = "Pixel"

    func resource(paused: Bool) -> String { rawValue + (paused ? "Paused" : "") }
    func image(points: CGFloat, paused: Bool = false) -> NSImage? {
        guard let url = Bundle.main.url(forResource: resource(paused: paused), withExtension: "icns"),
              let image = NSImage(contentsOf: url) else { return nil }
        image.size = NSSize(width: points, height: points)
        image.isTemplate = false
        image.accessibilityDescription = rawValue + (paused ? ", paused" : "")
        return image
    }
}

struct IconSelection: Equatable {
    var app: Keycap = .sakura
    var dock: Keycap = .sakura
    private static let key = "IconSelection"

    static func load(_ defaults: UserDefaults = .standard) -> Self {
        let pair = defaults.dictionary(forKey: key) as? [String:String] ?? [:]
        let legacy = Keycap(rawValue: pair["design"] ?? "") ?? .sakura
        return Self(app: Keycap(rawValue: pair["app"] ?? "") ?? (pair["target"] == "Dock" ? .sakura : legacy),
                    dock: Keycap(rawValue: pair["dock"] ?? "") ?? (pair["target"] == "Menu bar" ? .sakura : legacy))
    }
    func save(_ defaults: UserDefaults = .standard) {
        defaults.set(["app": app.rawValue, "dock": dock.rawValue], forKey: Self.key)
    }
    static func reset(_ defaults: UserDefaults = .standard) { defaults.removeObject(forKey: key) }
}

struct IconPicker: View {
    @Binding var selection: IconSelection
    let paused: Bool

    var body: some View {
        Section {
            row("App icon", $selection.app)
            row("Dock icon", $selection.dock)
        } header: { Text("Icons") } footer: {
            Text("The app icon appears in the menu bar. Finder uses Sakura. A pause badge appears in the menu bar and Dock when Kanata is stopped.")
        }
    }

    private func row(_ title: String, _ value: Binding<Keycap>) -> some View {
        HStack {
            Text(title).frame(width: 72, alignment: .leading)
            ForEach(Keycap.allCases, id: \.self) { design in
                let selected = value.wrappedValue == design
                Button { value.wrappedValue = design } label: {
                    VStack(spacing: 2) {
                        if let art = design.image(points: 40, paused: paused) {
                            Image(nsImage: art).accessibilityHidden(true)
                        }
                        Text(design.rawValue).font(.callout)
                    }.frame(maxWidth: .infinity).padding(.vertical, 5)
                    .contentShape(Rectangle())
                    .overlay(RoundedRectangle(cornerRadius: 8).strokeBorder(Color.accentColor, lineWidth: selected ? 2 : 0))
                }.buttonStyle(.plain).accessibilityLabel("\(title): \(design.rawValue)")
                    .accessibilityAddTraits(selected ? .isSelected : [])
            }
        }
    }
}