import AppKit
import CryptoKit

struct GUIUpdateError: LocalizedError {
    let errorDescription: String?
    init(_ message: String) { errorDescription = message }
}

struct GUIVersion: Comparable {
    let text: String
    private let parts: [UInt32]
    init(_ text: String) throws {
        parts = text.split(separator: ".").compactMap { UInt32($0) }
        guard parts.count == 3, parts.map(String.init).joined(separator: ".") == text else {
            throw GUIUpdateError("Expected a stable Kanata GUI version.")
        }
        self.text = text
    }
    static func < (lhs: Self, rhs: Self) -> Bool { lhs.parts.lexicographicallyPrecedes(rhs.parts) }
}

final class GitHubTransport: NSObject, URLSessionTaskDelegate {
    func urlSession(_ session: URLSession, task: URLSessionTask,
                    willPerformHTTPRedirection response: HTTPURLResponse, newRequest request: URLRequest,
                    completionHandler: @escaping (URLRequest?) -> Void) {
        let url = request.url
        let allowed = task.originalRequest?.url?.host == "github.com" && url?.scheme == "https"
            && url?.host == "release-assets.githubusercontent.com" && url?.port == nil
            && url?.user == nil && url?.password == nil
        completionHandler(allowed ? request : nil)
    }

    static func get(_ url: URL, limit: Int) async throws -> Data {
        let config = URLSessionConfiguration.ephemeral
        config.timeoutIntervalForRequest = 20
        config.timeoutIntervalForResource = 180
        config.httpAdditionalHeaders = ["User-Agent": "KanataGUI-Update"]
        let session = URLSession(configuration: config, delegate: GitHubTransport(), delegateQueue: nil)
        defer { session.invalidateAndCancel() }
        let (stream, response) = try await session.bytes(from: url)
        guard let http = response as? HTTPURLResponse, http.statusCode == 200 else {
            throw GUIUpdateError("GitHub did not return the release. Try again later.")
        }
        var data = Data()
        for try await byte in stream {
            guard data.count < limit else { throw GUIUpdateError("Release exceeds expected size.") }
            data.append(byte)
        }
        try Task.checkCancellation()
        return data
    }
}

struct GUIRelease {
    private struct Metadata: Decodable {
        let tag_name: String
        let draft, prerelease, immutable: Bool
        let assets: [Asset]
        struct Asset: Decodable {
            let name, state, browser_download_url: String
            let size: Int
            let digest: String?
        }
    }
    let version: GUIVersion
    let url: URL
    let digest: String
    private let size: Int

    static func check(after current: GUIVersion) async throws -> Self? {
        let api = URL(string: "https://api.github.com/repos/plasmadice/kanata-gui/releases/latest")!
        return try offer(await GitHubTransport.get(api, limit: 1_048_576), after: current)
    }

    static func offer(_ data: Data, after current: GUIVersion) throws -> Self? {
        let info = try JSONDecoder().decode(Metadata.self, from: data)
        guard !info.draft, !info.prerelease, info.tag_name.hasPrefix("v") else {
            throw GUIUpdateError("GitHub did not return a stable GUI release.")
        }
        let version = try GUIVersion(String(info.tag_name.dropFirst()))
        guard version > current else { return nil }
        let name = "Kanata-GUI-\(version.text)-arm64-adhoc.dmg"
        let matches = info.assets.filter { $0.name == name }
        let path = "https://github.com/plasmadice/kanata-gui/releases/download/\(info.tag_name)/\(name)"
        guard info.immutable, matches.count == 1, let asset = matches.first,
              asset.state == "uploaded", asset.browser_download_url == path,
              (1...67_108_864).contains(asset.size), let hash = asset.digest,
              hash.hasPrefix("sha256:"), hash.utf8.count == 71,
              hash.dropFirst(7).utf8.allSatisfy({ "0123456789abcdef".utf8.contains($0) }) else {
            throw GUIUpdateError("No verified immutable Apple Silicon image for this release. Check GitHub Releases.")
        }
        return Self(version: version, url: URL(string: path)!, digest: String(hash.dropFirst(7)), size: asset.size)
    }

    func verify(_ bytes: Data) throws {
        guard bytes.count == size, SHA256.hash(data: bytes).map({ String(format: "%02x", $0) }).joined() == digest else {
            throw GUIUpdateError("Incomplete download or SHA-256 mismatch. Nothing installed.")
        }
    }

    func download() async throws -> Data {
        let bytes = try await GitHubTransport.get(url, limit: size)
        try verify(bytes)
        return bytes
    }
}

@MainActor final class GUIUpdater: ObservableObject {
    enum Phase: Equatable {
        case idle, checking, current, available(String), downloading, installing
        case relaunchRequired(String), failed(String)
    }
    let installed: String
    @Published private(set) var phase: Phase = .idle
    private(set) var backup: URL?
    private var offer: GUIRelease?
    private var confirming = false
    private var reopen = false
    private let lookup: (GUIVersion) async throws -> GUIRelease?
    private let fetch: (GUIRelease) async throws -> Data

    init(installed: String = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "Unknown",
         lookup: @escaping (GUIVersion) async throws -> GUIRelease? = GUIRelease.check,
         fetch: @escaping (GUIRelease) async throws -> Data = { try await $0.download() }) {
        self.installed = installed
        self.lookup = lookup
        self.fetch = fetch
    }

    var busy: Bool { confirming || phase == .checking || phase == .downloading || phase == .installing }

    func check(completion: @escaping (Phase) -> Void = { _ in }) {
        guard !busy, backup == nil else {
            completion(.failed("Finish the current GUI update first."))
            return
        }
        offer = nil
        phase = .checking
        Task {
            do {
                offer = try await lookup(GUIVersion(installed))
                phase = offer.map { .available($0.version.text) } ?? .current
            } catch { phase = .failed(error.localizedDescription) }
            completion(phase)
        }
    }

    func install() {
        install { release in
            let alert = NSAlert()
            alert.messageText = "Install Kanata GUI \(release.version.text)?"
            alert.informativeText = "Replace this app only, then relaunch separately. GitHub hosts this immutable release from plasmadice/kanata-gui. It is ad-hoc signed, not notarized. macOS may require approval.\n\nSHA-256: \(release.digest)"
            alert.addButton(withTitle: "Cancel")
            alert.addButton(withTitle: "Download and Install").keyEquivalent = ""
            return alert.runModal() == .alertSecondButtonReturn
        }
    }

    func install(confirm: (GUIRelease) -> Bool) {
        guard !busy, let release = offer, phase == .available(release.version.text) else { return }
        confirming = true
        defer { confirming = false }
        guard confirm(release) else { return }
        offer = nil
        phase = .downloading
        Task {
            do {
                let data = try await fetch(release)
                let app = Bundle.main.bundleURL
                let current = try GUIVersion(installed)
                let userApps = FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent("Applications").path
                guard ["/Applications", userApps].contains(app.deletingLastPathComponent().path),
                      Bundle.main.bundleIdentifier == "dev.kanata-gui.app",
                      let value = Bundle.main.object(forInfoDictionaryKey: "CFBundleVersion") as? String,
                      let build = Int(value) else {
                    throw GUIUpdateError("Run Kanata GUI.app from Applications to install updates.")
                }
                phase = .installing
                backup = try await Task.detached(priority: .userInitiated) {
                    try GUIInstaller.exchange(data, release: release, app: app, current: current, build: build)
                }.value
                phase = .relaunchRequired(release.version.text)
            } catch { phase = .failed(error.localizedDescription) }
        }
    }

    func relaunch() {
        guard case .relaunchRequired = phase else { return }
        reopen = true
        NSApp.terminate(nil)
        // Quit cancelled (including a stop-on-quit warning). Never reopen on a later ordinary quit.
        reopen = false
    }

    func applicationWillTerminate() {
        guard reopen else { return }
        do { try Self.scheduleOpen(Bundle.main.bundleURL, after: getpid()) }
        catch { NSLog("Reopen Kanata GUI manually from Applications.") }
    }

    static func scheduleOpen(_ url: URL, after pid: pid_t) throws {
        // Wait for the old process before Launch Services resolves the app. No interpolated shell text.
        let waiter = Process()
        waiter.executableURL = URL(fileURLWithPath: "/bin/sh")
        waiter.arguments = ["-c", """
            i=0
            while kill -0 "$1" 2>/dev/null; do
                i=$((i+1)); [ "$i" -lt 150 ] || exit 1
                /bin/sleep 0.2
            done
            exec /usr/bin/open "$2"
            """, "reopen", String(pid), url.path]
        waiter.standardInput = FileHandle.nullDevice
        waiter.standardOutput = FileHandle.nullDevice
        waiter.standardError = FileHandle.nullDevice
        try waiter.run()
    }
}
