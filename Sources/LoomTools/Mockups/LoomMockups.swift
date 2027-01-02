#if DEBUG
import Foundation
import LoomCore
import LoomUI

private func mockupQuery<T: Decodable>(_ type: T.Type, _ action: String, _ fields: [String: Any]) -> T? {
    var request = fields
    request["action"] = action
    return try? JSONDecoder().decode(type, from: LoomToolRequest.run("mockup", request))
}

public enum LoomMockupPresentation: String, CaseIterable, Decodable {
    case modal
    case page

    public static func resolve(flag: String?, meta: LoomRecord) -> LoomMockupPresentation {
        mockupQuery(Self.self, "presentation", ["flag": flag as Any, "presentation": meta["presentation"]?.asString as Any]) ?? .page
    }

    public var screenPresentation: String {
        mockupQuery(String.self, "screen", ["flag": rawValue]) ?? rawValue
    }
}

public struct LoomMockup: Equatable {
    public let name: String
    public let source: URL
    public let data: URL?
}

public struct LoomMockupError: Error, CustomStringConvertible {
    public let description: String
    public init(_ description: String) { self.description = description }
}

public enum LoomMockupLibrary {
    public static let declaration = LoomLibrary(name: "mock", summary: "Fake data and harmless actions for Debug mockups. Mockups never reach the account.", functions: [
        LoomFunction("state", ["name"], access: .public, summary: "The value under name in the mockup's <name>.json, or nil."),
        LoomFunction("toast", ["text"], kind: .action, access: .public, summary: "Shows text in a toast."),
        LoomFunction("log", ["text"], kind: .action, access: .public, summary: "Writes text to the app log."),
        LoomFunction("close", kind: .action, access: .public, summary: "Closes the mockup."),
    ])

    public static func registry(profile: LoomHostProfile = .current) -> LoomLibraries {
        let libraries = profile.libraries()
        libraries.declare(declaration)
        return libraries
    }

    public static func make(state: [String: Value], toast: @escaping (String) -> Void, log: @escaping (String) -> Void, close: @escaping () -> Void) -> LoomLibraries {
        let libraries = LoomLibraries([declaration])
        libraries.implement("mock.state") { args in
            guard let name = args.first?.asString else { return .null }
            return state[name] ?? .null
        }
        libraries.implementAction("mock.toast") { args, _ in toast(args.first?.text ?? "") }
        libraries.implementAction("mock.log") { args, _ in log(args.first?.text ?? "") }
        libraries.implementAction("mock.close") { _, _ in close() }
        return libraries
    }
}

public final class LoomMockupFolder {
    public let directory: URL

    public init(directory: URL) {
        self.directory = directory.standardizedFileURL
    }

    public convenience init(checkout root: URL) {
        self.init(directory: root.appendingPathComponent("mockups", isDirectory: true))
    }

    private struct Entry: Decodable {
        let name: String
        let source: String
        let data: String?
    }

    private func entries(_ name: String?) -> [LoomMockup] {
        let rows = mockupQuery([Entry].self, "list", ["directory": directory.path, "name": name as Any])
        return (rows ?? []).map { LoomMockup(name: $0.name, source: URL(fileURLWithPath: $0.source), data: $0.data.map { URL(fileURLWithPath: $0) }) }
    }

    public func list() -> [LoomMockup] { entries(nil) }

    public func mockup(named name: String) -> LoomMockup? { entries(name).first }

    public func state(_ name: String) throws -> [String: Value] {
        guard let raw = try? LoomToolRequest.run("mockup", ["action": "state", "directory": directory.path, "name": name]),
              let text = String(data: raw, encoding: .utf8) else {
            throw LoomMockupError("\(name).json must be a JSON object.")
        }
        switch LoomJSON.parse(text) {
        case let .record(record)?: return record.dictionary
        case let .string(message)?: throw LoomMockupError(message)
        default: throw LoomMockupError("\(name).json must be a JSON object.")
        }
    }

    public func compile(_ name: String, prelude: String) throws -> Document {
        guard let mockup = mockup(named: name) else { throw LoomMockupError("No mockup named \(name).") }
        guard let source = mockupQuery(String.self, "source", ["directory": directory.path, "name": name]) else {
            throw LoomMockupError("Cannot read \(name).loom.")
        }
        do {
            return try LoomCompiler.compile(source, prelude: prelude, libraries: LoomMockupLibrary.registry(), trust: .app,
                                            modules: LoomModules.fileResolver(root: directory), sourceID: mockup.source.path)
        } catch let error as CompileError {
            if let file = error.file, file != mockup.source.path {
                throw LoomCompilationFailure(message: "\(file):\(error)")
            }
            throw LoomCompilationFailure(message: error.message, line: error.line, column: error.column)
        }
    }

    public func stamps() -> [String: Date] {
        let values = mockupQuery([String: TimeInterval].self, "stamps", ["directory": directory.path]) ?? [:]
        return values.mapValues { Date(timeIntervalSince1970: $0) }
    }

    public static func changedNames(from old: [String: Date], to new: [String: Date]) -> Set<String> {
        mockupQuery(Set<String>.self, "changed", ["old": old.mapValues(\.timeIntervalSinceReferenceDate), "new": new.mapValues(\.timeIntervalSinceReferenceDate)]) ?? []
    }

    public final class Watch {
        private let timer: DispatchSourceTimer

        fileprivate init(_ timer: DispatchSourceTimer) {
            self.timer = timer
        }

        deinit { timer.cancel() }
    }

    public func watch(interval: DispatchTimeInterval = .milliseconds(120), _ handler: @escaping (Set<String>) -> Void) -> Watch {
        let queue = DispatchQueue(label: "loom.mockups", qos: .userInitiated)
        let timer = DispatchSource.makeTimerSource(queue: queue)
        var last = stamps()
        timer.schedule(deadline: .now() + interval, repeating: interval, leeway: .milliseconds(20))
        timer.setEventHandler { [weak self] in
            guard let self else { return }
            let next = self.stamps()
            guard next != last else { return }
            let changed = Self.changedNames(from: last, to: next)
            last = next
            if !changed.isEmpty { DispatchQueue.main.async { handler(changed) } }
        }
        timer.resume()
        return Watch(timer)
    }
}

public final class LoomMockupImages: LoomImageSource {
    public static let prefix = "mockup:"
    private let folder: LoomMockupFolder
    public typealias Decode = (URL, @escaping (CGImage?, Bool) -> Void) -> LoomImageRequest

    private final class CachedImage {
        let stamp: String?
        let image: CGImage

        init(stamp: String?, image: CGImage) {
            self.stamp = stamp
            self.image = image
        }
    }

    private let fallback: LoomImageSource?
    private let decode: Decode?
    private let images = NSCache<NSString, CachedImage>()

    public init(folder: LoomMockupFolder, fallback: LoomImageSource?, decode: Decode? = nil) {
        self.folder = folder
        self.fallback = fallback
        self.decode = decode
        images.countLimit = 64
        images.totalCostLimit = 16 << 20
    }

    public func url(_ name: String) -> URL? {
        mockupQuery(String.self, "image", ["directory": folder.directory.path, "name": name]).map { URL(fileURLWithPath: $0) }
    }

    public func handles(_ name: String) -> Bool {
        name.hasPrefix(Self.prefix) || fallback?.handles(name) == true
    }

    public func hasReadyImage(_ name: String, size: CGSize, scale: CGFloat, options: LoomImageOptions) -> Bool {
        !name.hasPrefix(Self.prefix) && fallback?.hasReadyImage(name, size: size, scale: scale, options: options) == true
    }

    public func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (CGImage?, Bool) -> Void) -> LoomImageRequest? {
        guard name.hasPrefix(Self.prefix) else { return fallback?.loadImage(name, size: size, scale: scale, update: update) }
        guard let url = url(name) else { update(nil, false); return nil }
        if let decode { return decode(url, update) }
        let key = url.path as NSString
        let stamp = mockupQuery(String.self, "stamp", ["directory": folder.directory.path, "name": name])
        if let cached = images.object(forKey: key) {
            if cached.stamp == stamp {
                update(cached.image, false)
                return nil
            }
            images.removeObject(forKey: key)
        }
        let data = mockupQuery(String.self, "image-data", ["directory": folder.directory.path, "name": name]).flatMap { Data(base64Encoded: $0) }
        let image = data.flatMap { LoomImage(data: $0)?.cgImage }
        if let image, let stamp {
            let bytes = image.bytesPerRow.multipliedReportingOverflow(by: image.height)
            if !bytes.overflow, bytes.partialValue <= images.totalCostLimit {
                images.setObject(CachedImage(stamp: stamp, image: image), forKey: key, cost: bytes.partialValue)
            }
        }
        update(image, false)
        return nil
    }
}
#endif
