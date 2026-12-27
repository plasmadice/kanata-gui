import Foundation
import CryptoKit

@main struct UpdaterTests {
    static func main() async throws {
        let installed = try GUIVersion("0.9.9")
        let next = try GUIVersion("0.10.0")
        precondition(next > installed && !(installed > installed))
        for invalid in ["1.2", "01.0.0", "1.2.3-beta", "1.2.+3", "1.2.3.", "1.2.3/.."] {
            precondition((try? GUIVersion(invalid)) == nil)
        }
        print("PASS stable numeric versions")
        let body = Data("abc".utf8)
        let image = "Kanata-GUI-0.10.0-arm64-adhoc.dmg"
        let digest = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        let json = """
        {"tag_name":"v0.10.0","draft":false,"prerelease":false,"immutable":true,
        "assets":[{"name":"\(image)","size":3,"digest":"sha256:\(digest)","state":"uploaded",
        "browser_download_url":"https://github.com/plasmadice/kanata-gui/releases/download/v0.10.0/\(image)"}]}
        """
        func check(_ data: String, _ current: GUIVersion) throws -> GUIRelease? {
            try GUIRelease.offer(Data(data.utf8), after: current)
        }
        let release = try check(json, installed)!
        let same = try check(json, next), older = try check(json, GUIVersion("1.0.0"))
        precondition(release.version == next && same == nil && older == nil)
        for (key, bad) in [("immutable\":true", "immutable\":false"), ("false", "true"),
                           ("arm64", "intel"), ("github.com", "example.org"), ("uploaded", "new"),
                           ("sha256:", ""), ("plasmadice", "other")] {
            precondition((try? check(json.replacingOccurrences(of: key, with: bad), installed)) == nil)
        }
        try release.verify(body)
        for bad in [Data(), Data("ab".utf8), Data("abd".utf8)] {
            precondition((try? release.verify(bad)) == nil)
        }
        print("PASS availability, origin, immutability, incomplete and corrupt images")
        let updater = GUIUpdater(installed: installed.text, lookup: { _ in release },
                                 fetch: { _ in throw URLError(.networkConnectionLost) })
        precondition(updater.installed == installed.text)
        updater.check()
        updater.check()
        precondition(updater.phase == .checking)
        while updater.phase == .checking { await Task.yield() }
        precondition(updater.phase == .available(next.text))
        updater.install { _ in false }
        precondition(updater.phase == .available(next.text))
        updater.install { _ in true }
        precondition(updater.phase == .downloading)
        while updater.phase == .downloading { await Task.yield() }
        guard case .failed = updater.phase else { fatalError("Lost download did not fail") }
        updater.check()
        while updater.phase == .checking { await Task.yield() }
        precondition(updater.phase == .available(next.text))
        print("PASS check, cancel, network failure, retry")
        if CommandLine.arguments.contains("--fixture") {
            let dir = URL(fileURLWithPath: CommandLine.arguments.last!).resolvingSymlinksInPath()
            let app = dir.appendingPathComponent("old/Kanata GUI.app")
            let candidate = try check(String(contentsOf: dir.appendingPathComponent("release.json"), encoding: .utf8), installed)!
            let data = try Data(contentsOf: dir.appendingPathComponent(image))
            func install(_ validate: () throws -> Void = {}) throws -> URL {
                try GUIInstaller.exchange(data, release: candidate, app: app, current: installed, build: 2, afterSwap: validate)
            }
            var swapped = false
            let failed = try? install { swapped = true; throw GUIUpdateError("Injected readback failure") }
            precondition(swapped && failed == nil)
            try GUIInstaller.validate(app, version: installed, build: 2)
            let backup = try install()
            try GUIInstaller.validate(backup, version: installed, build: 2)
            try GUIInstaller.validate(app, version: next, build: 3)
            precondition((try? install()) == nil)
            precondition((try? GUIInstaller.validate(app, version: installed, build: 2)) == nil)
            let quarantined = try app.resourceValues(forKeys: [.quarantinePropertiesKey]).quarantineProperties
            precondition(quarantined != nil)
            let exe = app.appendingPathComponent("Contents/MacOS/KanataGUI")
            try Data("damage".utf8).write(to: exe)
            precondition((try? GUIInstaller.validate(app, version: next, build: 3)) == nil)
            print("PASS DMG, rollback, verified replacement, stale install, damaged executable")
        }
        if CommandLine.arguments.contains("--reopen") {
            try GUIUpdater.scheduleOpen(URL(fileURLWithPath: CommandLine.arguments.last!), after: getpid())
        }
        if CommandLine.arguments.contains("--reject") {
            let url = URL(fileURLWithPath: CommandLine.arguments.last!).resolvingSymlinksInPath()
            if (try? GUIInstaller.validate(url, version: next, build: 3)) != nil {
                print("FAIL incompatible Mach-O accepted")
                exit(1)
            }
            print("PASS incompatible Mach-O rejected")
        }
        if CommandLine.arguments.contains("--bundle") {
            let url = URL(fileURLWithPath: CommandLine.arguments.last!).resolvingSymlinksInPath()
            try GUIInstaller.validate(url, version: GUIVersion("0.4.2"), build: 18)
            print("PASS production bundle validation")
        }
        if CommandLine.arguments.contains("--online") {
            let result = try await GUIRelease.check(after: GUIVersion("0.4.2"))
            print("GitHub latest:", result?.version.text ?? "no newer release")
            // Historical mutable asset: exercise the real redirect only. Never mount or install it.
            let url = URL(string: "https://github.com/plasmadice/kanata-gui/releases/download/v0.4.0/Kanata-GUI-0.4.0-arm64-adhoc.dmg")!
            let bytes = try await GitHubTransport.get(url, limit: 3_843_011)
            let sha = SHA256.hash(data: bytes).map { String(format: "%02x", $0) }.joined()
            precondition(sha == "0b8e6ddd0cd96fb1be25ee77a02ba5ffe33d078707ee81d0ab33b66abfd5839b")
            print("PASS anonymous GitHub asset redirect and digest")
        }
    }
}
