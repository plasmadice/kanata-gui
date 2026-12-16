import AppKit

@main struct Integration {
  static func main() throws {
    let app = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true).standardizedFileURL
    for file in [app, URL(fileURLWithPath: "/Library/KanataGUI/kanata")] {
      let pb = NSPasteboard.withUniqueName()
      defer { pb.releaseGlobally() }
      precondition(pb.writeObjects([PermissionDrag.writer(file)]))
      precondition(pb.types?.contains(.fileURL) == true)
      let urls =
        pb.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]
      precondition(urls?.first?.path == file.path)
    }
    print("PASS: native file URLs for installed app and engine")
  }
}
