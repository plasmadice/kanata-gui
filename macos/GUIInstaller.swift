import Foundation
import CoreServices
import MachO

// No privileged helper, component installation, preference writes or keymap access.
enum GUIInstaller {
    private static let fm = FileManager.default
    private static let invalid = GUIUpdateError("Unexpected Kanata GUI bundle, version, architecture or minimum OS.")

    private static func run(_ path: String, _ arguments: [String]) throws {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: path)
        p.arguments = arguments
        p.standardInput = FileHandle.nullDevice
        p.standardOutput = FileHandle.nullDevice
        try p.run()
        p.waitUntilExit()
        guard p.terminationReason == .exit, p.terminationStatus == 0 else {
            throw GUIUpdateError("\(p.executableURL!.lastPathComponent) rejected the GUI update. Check the image and available space.")
        }
    }

    private static func info(_ app: URL) throws -> [String: Any] {
        let bytes = try Data(contentsOf: app.appendingPathComponent("Contents/Info.plist"))
        guard let dict = try PropertyListSerialization.propertyList(from: bytes, format: nil) as? [String: Any] else { throw invalid }
        return dict
    }

    // Match the thin package contract without requiring Xcode command-line tools at runtime.
    private static func checkBinary(_ url: URL) throws {
        let file = try FileHandle(forReadingFrom: url)
        defer { try? file.close() }
        guard let data = try file.read(upToCount: 1_048_576) else { throw invalid }
        try data.withUnsafeBytes { bytes in
            func word(_ offset: Int) throws -> UInt32 {
                guard offset <= bytes.count - 4 else { throw invalid }
                return bytes.loadUnaligned(fromByteOffset: offset, as: UInt32.self)
            }
            guard try word(0) == MH_MAGIC_64, try word(4) == UInt32(CPU_TYPE_ARM64),
                  try word(8) == 0, try word(12) == MH_EXECUTE else { throw invalid }
            var offset = MemoryLayout<mach_header_64>.size
            let end = offset + Int(try word(20))
            guard end <= bytes.count else { throw invalid }
            var found = false
            for _ in 0..<(try word(16)) {
                let size = Int(try word(offset + 4))
                guard size >= 8, offset + size <= end else { throw invalid }
                if try word(offset) == LC_BUILD_VERSION {
                    guard !found, size >= 24, try word(offset + 8) == PLATFORM_MACOS,
                          try word(offset + 12) == 14 << 16 else { throw invalid }
                    found = true
                }
                offset += size
            }
            guard found, offset == end else { throw invalid }
        }
    }

    static func validate(_ app: URL, version: GUIVersion, build: Int) throws {
        let plist = try info(app)
        guard app.resolvingSymlinksInPath().path == app.path,
              plist["CFBundleIdentifier"] as? String == "dev.kanata-gui.app",
              plist["CFBundleExecutable"] as? String == "KanataGUI",
              plist["CFBundlePackageType"] as? String == "APPL",
              plist["CFBundleShortVersionString"] as? String == version.text,
              plist["CFBundleVersion"] as? String == String(build), build > 0,
              plist["LSMinimumSystemVersion"] as? String == "14.0",
              plist["LSMinimumSystemVersionByArchitecture"] == nil else { throw invalid }
        let bin = app.appendingPathComponent("Contents/MacOS")
        let executables = ["KanataGUI", "kg-control"]
        guard try fm.contentsOfDirectory(atPath: bin.path).sorted() == executables else { throw invalid }
        for name in executables {
            let url = bin.appendingPathComponent(name)
            guard url.resolvingSymlinksInPath().path == url.path, fm.isExecutableFile(atPath: url.path),
                  try url.resourceValues(forKeys: [.isRegularFileKey]).isRegularFile == true else { throw invalid }
            try checkBinary(url)
        }
        try run("/usr/bin/codesign", ["--verify", "--deep", "--strict", app.path])
    }

    private static func swap(_ a: URL, _ b: URL) throws {
        guard renamex_np(a.path, b.path, UInt32(RENAME_SWAP)) == 0 else {
            throw GUIUpdateError("Cannot exchange app bundles. Check write access to Applications.")
        }
    }

    static func exchange(_ bytes: Data, release: GUIRelease, app: URL, current: GUIVersion,
                         build: Int, afterSwap: () throws -> Void = {}) throws -> URL {
        try release.verify(bytes)
        guard release.version > current, app.lastPathComponent == "Kanata GUI.app" else { throw invalid }
        let parent = app.deletingLastPathComponent()
        let lock = open(parent.path, O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)
        guard lock >= 0 else { throw invalid }
        defer { close(lock) }
        guard flock(lock, LOCK_EX | LOCK_NB) == 0 else { throw GUIUpdateError("Applications is busy. Try again.") }
        try validate(app, version: current, build: build)
        let work = parent.appendingPathComponent(".KanataGUI-\(UUID().uuidString).noindex")
        guard mkdir(work.path, 0o700) == 0 else {
            throw GUIUpdateError("Cannot stage the GUI. Check write access and available space in Applications.")
        }
        let image = work.appendingPathComponent("update.dmg")
        let mount = work.appendingPathComponent("volume")
        let staged = work.appendingPathComponent("Kanata GUI.app")
        var mounted = false, retainBackup = false
        defer {
            if mounted { try? run("/usr/bin/hdiutil", ["detach", mount.path]) }
            try? fm.removeItem(at: image)
            // Never recurse into a possibly mounted volume or remove a recovery copy.
            if !retainBackup { try? fm.removeItem(at: staged) }
            _ = rmdir(mount.path)
            _ = rmdir(work.path)
        }
        try bytes.write(to: image, options: .withoutOverwriting)
        try run("/usr/bin/hdiutil", ["attach", "-readonly", "-nobrowse", "-noautoopen", "-mountpoint", mount.path, image.path])
        mounted = true
        let source = mount.appendingPathComponent("Kanata GUI.app")
        guard let number = try info(source)["CFBundleVersion"] as? String,
              let next = Int(number), next > build else { throw invalid }
        try validate(source, version: release.version, build: next)
        try fm.copyItem(at: source, to: staged)
        try run("/usr/bin/hdiutil", ["detach", mount.path])
        mounted = false
        let properties: [String: Any] = [kLSQuarantineTypeKey as String: kLSQuarantineTypeWebDownload as String,
                                         kLSQuarantineDataURLKey as String: release.url]
        try (staged as NSURL).setResourceValue(properties, forKey: .quarantinePropertiesKey)
        guard try staged.resourceValues(forKeys: [.quarantinePropertiesKey]).quarantineProperties != nil else {
            throw GUIUpdateError("Could not preserve macOS download quarantine.")
        }
        try validate(staged, version: release.version, build: next)
        try validate(app, version: current, build: build)
        try Task.checkCancellation()
        try swap(app, staged)
        retainBackup = true
        do {
            try validate(app, version: release.version, build: next)
            try validate(staged, version: current, build: build)
            try afterSwap()
        } catch {
            do {
                try swap(app, staged)
                try validate(app, version: current, build: build)
                retainBackup = false
            } catch {
                throw GUIUpdateError("Rollback could not be verified. Do not relaunch. Inspect \(work.path) and the app.")
            }
            throw GUIUpdateError("Installation failed verification. Restored the previous GUI.")
        }
        return staged
    }
}
