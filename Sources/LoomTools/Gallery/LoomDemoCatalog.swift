import Foundation
#if canImport(FoundationNetworking)
import FoundationNetworking
#endif
import LoomAssetClient
import LoomAssetWire
import LoomApp; import LoomCore
#if LOOM_PORTABLE
import LoomTools
#endif
import LoomUI

public final class LoomDemoCatalog {
    public struct Snapshot {
        public let engine: [LoomGalleryPage]
        public let telegram: [LoomGalleryPage]

        public static let empty = Snapshot(engine: [], telegram: [])

        public var isEmpty: Bool { engine.isEmpty && telegram.isEmpty }
        public var counts: (engine: Int, telegram: Int) { (engine.count, telegram.count) }
    }

    public static let repository = "TelegramMessenger/Loom-demo"
    public static let branch = "main"
    public static let shared = LoomDemoCatalog()

    public static var parsesInServices = false
    public static var decodeImage: ((Data) -> LoomPixelImage?)?

    private struct Page: Decodable {
        struct Module: Decodable {
            let `import`: String
            let file: String
        }

        let id: String
        let section: String
        let title: String
        let summary: String
        let path: String
        let modules: [Module]
        let images: [String: String]
    }

    private static let revisionLength = 40
    private static let manifests = ["engine-manifest.json", "telegram-manifest.json"]
    private static let maximumManifestSize = 64 * 1024
    private static let maximumFileSize = 2 * 1024 * 1024

    private let root: URL
    private let base: URL
    private let revisionEndpoint: URL?
    private let session: URLSession
    private let queue = DispatchQueue(label: "LoomDemoCatalog", qos: .utility)
    private let lock = NSLock()
    private var loaded: Snapshot?
    private var refreshing: [(Snapshot?) -> Void] = []
    private var progressHandlers: [(Int, Int) -> Void] = []
    private var cancelled = false

    public convenience init(root: URL? = nil, base: URL? = nil, session: URLSession = .shared) {
        let defaultBase = URL(string: "https://raw.githubusercontent.com/\(Self.repository)/\(Self.branch)/")!
        let revisionEndpoint = base == nil ? URL(string: "https://api.github.com/repos/\(Self.repository)/commits/\(Self.branch)") : nil
        self.init(root: root, base: base ?? defaultBase, session: session, revisionEndpoint: revisionEndpoint)
    }

    init(root: URL?, base: URL, session: URLSession, revisionEndpoint: URL?) {
        self.root = root ?? Self.defaultRoot
        self.base = base
        self.session = session
        self.revisionEndpoint = revisionEndpoint
    }

    private static var defaultRoot: URL {
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first ?? FileManager.default.temporaryDirectory
        return support.appendingPathComponent("Loom Demos", isDirectory: true)
    }

    private var current: URL {
        if let override = ProcessInfo.processInfo.environment["LOOM_DEMOS_DIR"], !override.isEmpty {
            return URL(fileURLWithPath: override, isDirectory: true)
        }
        return root.appendingPathComponent("current", isDirectory: true)
    }

    public func load(_ completion: @escaping (Snapshot) -> Void) {
        queue.async { [self] in
            lock.lock()
            let cached = loaded
            lock.unlock()
            let snapshot = cached ?? LoomDemoCatalog.read(current)
            lock.lock()
            loaded = snapshot
            lock.unlock()
            DispatchQueue.main.async { completion(snapshot) }
        }
    }

    public var updatedAt: Date? {
        let manifest = current.appendingPathComponent(LoomDemoCatalog.manifests[0])
        return (try? FileManager.default.attributesOfItem(atPath: manifest.path))?[.modificationDate] as? Date
    }

    public func cancel() {
        lock.lock()
        cancelled = true
        lock.unlock()
    }

    public func refresh(progress: ((Int, Int) -> Void)? = nil, completion: @escaping (Snapshot?) -> Void) {
        lock.lock()
        refreshing.append(completion)
        if let progress { progressHandlers.append(progress) }
        let first = refreshing.count == 1
        if first { cancelled = false }
        lock.unlock()
        guard first else { return }
        queue.async { [self] in
            let snapshot = download() ? LoomDemoCatalog.read(current) : nil
            lock.lock()
            if let snapshot {
                loaded = snapshot
            }
            let waiting = refreshing
            refreshing = []
            progressHandlers = []
            lock.unlock()
            DispatchQueue.main.async {
                waiting.forEach { $0(snapshot) }
            }
        }
    }

    private func download() -> Bool {
        guard !isCancelled else { return false }
        let target = root.appendingPathComponent("current", isDirectory: true)
        let revision = remoteRevision()
        if let revision, transferFiles(in: target, revision: revision, source: nil) {
            return !isCancelled
        }
        guard !isCancelled else { return false }
        let source = revision.map { base.deletingLastPathComponent().appendingPathComponent($0, isDirectory: true) } ?? base
        let staging = root.appendingPathComponent("staging-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: staging) }
        guard transferFiles(in: staging, revision: revision, source: source), !isCancelled else { return false }
        let backup = "previous-\(UUID().uuidString)"
        return !isCancelled && (try? Self.request(Bool.self, ["root": root.path, "staging": staging.lastPathComponent, "backup": backup])) == true
    }

    private func remoteRevision() -> String? {
        guard #available(macOS 10.15, *), let revisionEndpoint,
              let data = fetch(revisionEndpoint, limit: Self.revisionLength, accept: "application/vnd.github.sha"),
              data.count == Self.revisionLength,
              data.allSatisfy({ (48...57).contains($0) || (97...102).contains($0) }) else { return nil }
        return String(decoding: data, as: UTF8.self)
    }

    private func transferFiles(in folder: URL, revision: String?, source: URL?) -> Bool {
        guard let transfer = try? LoomToolRequest.DemoTransfer(folder: folder, revision: revision, reuse: source == nil) else { return false }
        func receive(_ path: String, limit: Int) -> Data? {
            guard !isCancelled else { return nil }
            guard let source else { return try? transfer.submit(path) }
            guard let data = fetch(path, from: source, limit: limit), (try? transfer.submit(path, data)) != nil else { return nil }
            return data
        }
        var manifests: [Any] = []
        for name in Self.manifests {
            guard let data = receive(name, limit: Self.maximumManifestSize), let manifest = try? Self.manifest(data) else { return false }
            manifests.append(manifest)
        }
        guard let ordered = try? Self.request([String].self, ["manifests": manifests]) else { return false }
        if source != nil { report(0, ordered.count) }
        for (index, path) in ordered.enumerated() {
            guard receive(path, limit: Self.maximumFileSize) != nil else { return false }
            if source != nil { report(index + 1, ordered.count) }
        }
        return (try? transfer.submit()) != nil
    }

    private var isCancelled: Bool {
        lock.lock()
        defer { lock.unlock() }
        return cancelled
    }

    private func report(_ done: Int, _ total: Int) {
        lock.lock()
        let handlers = progressHandlers
        lock.unlock()
        guard !handlers.isEmpty else { return }
        DispatchQueue.main.async {
            handlers.forEach { $0(done, total) }
        }
    }

    private func fetch(_ path: String, from base: URL, limit: Int) -> Data? {
        guard let url = URL(string: path, relativeTo: base)?.absoluteURL,
              url.scheme == base.scheme, url.host == base.host, url.path.hasPrefix(base.path) else { return nil }
        return fetch(url, limit: limit)
    }

    private func fetch(_ url: URL, limit: Int, accept: String? = nil) -> Data? {
        let semaphore = DispatchSemaphore(value: 0)
        var result: Data?
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 30)
        request.httpMethod = "GET"
        if let accept { request.setValue(accept, forHTTPHeaderField: "Accept") }
        session.downloadTask(with: request) { file, response, _ in
            defer { semaphore.signal() }
            guard let file, (response as? HTTPURLResponse)?.statusCode == 200,
                  let size = (try? FileManager.default.attributesOfItem(atPath: file.path))?[.size] as? NSNumber,
                  size.intValue > 0, size.intValue <= limit else { return }
            result = try? Data(contentsOf: file)
        }.resume()
        semaphore.wait()
        return result.flatMap { $0.count <= limit ? $0 : nil }
    }

    private static func request<T: Decodable>(_ type: T.Type, _ fields: [String: Any]) throws -> T {
        try JSONDecoder().decode(type, from: LoomToolRequest.run("demo", fields))
    }

    private static func manifest(_ data: Data) throws -> Any {
        guard !data.isEmpty, data.count <= maximumManifestSize else { throw LoomToolError("the demo manifest is over \(maximumManifestSize) bytes") }
        if parsesInServices { return try LoomAssetClient.shared.value(data, operation: .json).foundationObject }
        return try JSONSerialization.jsonObject(with: data)
    }

    static func read(_ folder: URL) -> Snapshot {
        Snapshot(engine: pages(folder, manifest: "engine-manifest.json"), telegram: pages(folder, manifest: "telegram-manifest.json"))
    }

    private static func pages(_ folder: URL, manifest name: String) -> [LoomGalleryPage] {
        guard let data = bytes(folder, name, limit: maximumManifestSize), let manifest = try? manifest(data),
              let pages = try? request([Page].self, ["manifest": manifest]) else { return [] }
        return pages.compactMap { entry in
            guard let source = text(folder, entry.path) else { return nil }
            var modules: [String: String] = [:]
            for module in entry.modules {
                guard let text = text(folder, module.file) else { return nil }
                modules[module.import] = text
            }
            var images: [String: LoomPixelImage] = [:]
            for (key, path) in entry.images {
                guard let data = bytes(folder, path, limit: maximumFileSize), let image = image(data) else { continue }
                images[key] = image
            }
            return LoomGalleryPage(id: entry.id, section: entry.section, title: entry.title, summary: entry.summary, source: source, modules: modules, images: images, path: entry.path)
        }
    }

    private static func image(_ data: Data) -> LoomPixelImage? {
        if parsesInServices {
            return decodeImage?(data)
        }
        return LoomImage(data: data)?.cgImage
    }

    private static func bytes(_ folder: URL, _ path: String, limit: Int) -> Data? {
        let url = folder.appendingPathComponent(path)
        guard let size = (try? FileManager.default.attributesOfItem(atPath: url.path))?[.size] as? NSNumber, size.intValue <= limit else { return nil }
        return try? Data(contentsOf: url)
    }

    private static func text(_ folder: URL, _ path: String) -> String? {
        bytes(folder, path, limit: maximumFileSize).flatMap { String(data: $0, encoding: .utf8) }
    }
}
