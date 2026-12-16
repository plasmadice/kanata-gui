import AppKit
import SwiftUI

// Keep the library out of settings.json: older managers rewrite that file on rollback.
struct ConfigLibrary {
    private let store: UserDefaults
    private static let key = "SavedConfigurations"
    private(set) var notes: [String: String] {
        didSet { store.set(notes, forKey: Self.key) }
    }
    var paths: [String] { notes.keys.sorted() }

    init(_ store: UserDefaults = .standard) {
        self.store = store
        notes = store.dictionary(forKey: Self.key) as? [String: String] ?? [:]
    }

    mutating func add(_ paths: [String]) {
        var updated = notes
        for path in paths where path.hasPrefix("/") && updated[path] == nil { updated[path] = "" }
        if updated != notes { notes = updated }
    }

    mutating func describe(_ path: String, _ description: String) {
        guard notes[path] != nil else { return }
        notes[path] = description.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    mutating func forget(_ path: String, selected: String) {
        guard path != selected else { return }
        notes.removeValue(forKey: path)
    }

    mutating func reset() {
        notes = [:]
        store.removeObject(forKey: Self.key)
    }
}

func completionMark(_ complete: Bool) -> some View {
  Image(systemName: complete ? "checkmark.circle.fill" : "circle")
      .foregroundStyle(complete ? Color.green : Color.secondary)
      .accessibilityLabel(complete ? "Complete" : "Not confirmed")
}

// Export the actual file URL, never image data, a symlink, or an application name.
final class PermissionDrag: NSImageView, NSDraggingSource {
  var file = URL(fileURLWithPath: "/")
  static func writer(_ url: URL) -> NSPasteboardWriting { url as NSURL }
  override func acceptsFirstMouse(for event: NSEvent?) -> Bool { true }
  override func mouseDown(with event: NSEvent) {}
  override func mouseDragged(with event: NSEvent) {
    guard let image, FileManager.default.fileExists(atPath: file.path) else { return }
    let item = NSDraggingItem(pasteboardWriter: Self.writer(file))
    item.setDraggingFrame(bounds, contents: image)
    beginDraggingSession(with: [item], event: event, source: self)
  }
  func draggingSession(
    _ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext
  ) -> NSDragOperation { .copy }
  override func resetCursorRects() { addCursorRect(bounds, cursor: .openHand) }
}
private struct DragImage: NSViewRepresentable {
  let file: URL
  func makeNSView(context: Context) -> PermissionDrag { PermissionDrag() }
  func updateNSView(_ view: PermissionDrag, context: Context) {
    view.file = file
    view.image =
      file.lastPathComponent == "kanata"
      ? (IconSelection.load().app.image(points: 70)
        ?? NSWorkspace.shared.icon(forFile: file.path))
      : NSWorkspace.shared.icon(forFile: file.path)
    view.imageScaling = .scaleProportionallyUpOrDown
    view.toolTip = file.path
    view.setAccessibilityLabel("Drag \(file.lastPathComponent) into System Settings")
  }
}
private struct DragGuide: View {
  let file: URL
  let pane: String
  var body: some View {
    VStack(spacing: 8) {
      DragImage(file: file).frame(width: 70, height: 70)
      Text(file.lastPathComponent == "kanata" ? "kanata · engine" : "Kanata GUI · app").font(
        .headline)
      Text("Drag this icon into \(pane), then turn on its switch.").multilineTextAlignment(.center)
        .fixedSize(horizontal: false, vertical: true)
      Text(file.path).font(.caption).foregroundStyle(.secondary).lineLimit(2).truncationMode(
        .middle
      ).textSelection(.enabled)
      Button("Show in Finder") { NSWorkspace.shared.activateFileViewerSelecting([file]) }
    }.padding(14).frame(width: 280)
  }
}
@MainActor final class PermissionPanel {
  private var panel: NSPanel?
  private var manager = false
  var visible: Bool { panel?.isVisible == true }
  func update(_ live: Int32) -> String? {
    guard let panel, panel.isVisible else { return nil }
    let pane = panel.title
    let input = pane == "Input Monitoring"
    let enabled = manager ? live & 128 != 0 : (live >> (input ? 0 : 2)) & 3 == 1
    guard enabled else {
      panel.subtitle = !manager && live & (input ? 256 : 512) != 0 ? "Switch is off" : ""
      return nil
    }
    close()
    return "\(pane) is on for \(manager ? "Kanata GUI" : "Kanata")."
  }
  func close() {
    panel?.close()
    panel = nil
  }
  static func origin(beside window: NSRect, size: NSSize, in area: NSRect) -> NSPoint? {
    let y = min(max(window.midY - size.height / 2, area.minY), area.maxY - size.height)
    for x in [window.maxX + 8, window.minX - size.width - 8] {
      let frame = NSRect(origin: NSPoint(x: x, y: y), size: size)
      if area.contains(frame) { return frame.origin }
    }
    return nil
  }

  // System Settings owns its window. Follow its bounds without requesting AX access.
  private static func settingsFrame() -> NSRect? {
    guard let app = NSRunningApplication.runningApplications(withBundleIdentifier: "com.apple.systempreferences").first,
          let top = NSScreen.screens.first?.frame.maxY,
          let windows = CGWindowListCopyWindowInfo(.optionOnScreenOnly, kCGNullWindowID) as? [[String: Any]]
    else { return nil }
    return windows.compactMap { info -> NSRect? in
      guard info[kCGWindowOwnerPID as String] as? Int32 == app.processIdentifier,
            info[kCGWindowLayer as String] as? Int == 0,
            let bounds = info[kCGWindowBounds as String] as? [String: Any],
            var rect = CGRect(dictionaryRepresentation: bounds as CFDictionary) else { return nil }
      rect.origin.y = top - rect.maxY
      return rect
    }.max { $0.width * $0.height < $1.width * $1.height }
  }
  func present(file: URL, pane: String) {
    close()
    manager = file == Bundle.main.bundleURL
    let view = NSHostingController(rootView: DragGuide(file: file, pane: pane))
    let p = NSPanel(contentViewController: view)
    p.title = pane
    p.styleMask = [.titled, .closable, .nonactivatingPanel]
    p.isReleasedWhenClosed = false
    p.level = .floating
    p.hidesOnDeactivate = false
    p.collectionBehavior = [.moveToActiveSpace, .fullScreenAuxiliary]
    p.setContentSize(view.view.fittingSize)
    let mouse = NSEvent.mouseLocation
    if let screen = NSScreen.screens.first(where: { $0.frame.contains(mouse) }) ?? NSScreen.main {
      let area = screen.visibleFrame
      p.setFrameTopLeftPoint(
        NSPoint(x: area.maxX - p.frame.width - 14, y: area.midY + p.frame.height / 2))
    }
    panel = p
    p.orderFrontRegardless()
    lastFrame = nil
    Timer.scheduledTimer(timeInterval: 0.2, target: self, selector: #selector(follow),
                         userInfo: p, repeats: true).fire()
  }

  private var lastFrame: NSRect?
  @objc private func follow(_ timer: Timer) {
    guard let panel, panel.isVisible, timer.userInfo as? NSPanel === panel else { timer.invalidate(); return }
    let frame = Self.settingsFrame()
    guard frame != lastFrame else { return } // Let the user reposition the guide between moves.
    lastFrame = frame
    guard let frame, let screen = NSScreen.screens.first(where: { $0.frame.contains(NSPoint(x: frame.midX, y: frame.midY)) }),
          let point = Self.origin(beside: frame, size: panel.frame.size, in: screen.visibleFrame) else { return }
    panel.setFrameOrigin(point)
  }
}