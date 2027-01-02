#if os(Linux) || os(Windows)
import CLoomHost
import Foundation
import PlatformServices

public final class HostPasteboard: PlatformPasteboard {
    private static let shared = HostPasteboard()
    private static let calls = NSLock()
    private static let scheduleLock = NSLock()
    private static var received: Data?
    private static var scheduler: (@escaping () -> Void) -> Void = HostMainQueue.async

    private init() {}

    public static func connect(schedule: ((@escaping () -> Void) -> Void)? = nil) -> HostPasteboard? {
        #if os(Linux)
        signal(SIGPIPE, SIG_IGN)
        scheduleLock.withLock { scheduler = schedule ?? HostMainQueue.async }
        return loom_pasteboard_connect({ offer in
            let run = HostPasteboard.scheduleLock.withLock { HostPasteboard.scheduler }
            run { offer() }
        }) ? shared : nil
        #else
        return shared
        #endif
    }

    private static func png(_ image: PlatformImage) -> Data? {
        guard let pixels = image.pixels?.premultipliedRGBA, let width = UInt32(exactly: image.width), let height = UInt32(exactly: image.height) else { return nil }
        return calls.withLock {
            received = nil
            return loom_pasteboard_encode(width, height, [UInt8](pixels), pixels.count) { HostPasteboard.store($0) } ? received : nil
        }
    }

    public var changeCount: Int { Int(loom_pasteboard_query_bytes(nil, 0, nil).change_count) }
    public var hasString: Bool { loom_pasteboard_query_bytes(nil, 0, nil).has_string }
    public var canReadImage: Bool { loom_pasteboard_query_bytes(nil, 0, nil).can_read_image }
    public var types: [PlatformPasteboardType] { itemContents().types }

    public var filePaths: [String]? {
        let files = itemContents().files
        #if os(Windows)
        return files.isEmpty ? nil : files.compactMap(Self.windowsPath)
        #else
        return files.isEmpty ? nil : files.map(\.path)
        #endif
    }

    package static func windowsPath(_ url: URL) -> String? {
        guard url.isFileURL, let parts = URLComponents(url: url, resolvingAgainstBaseURL: true),
              parts.percentEncodedQuery == nil, parts.percentEncodedFragment == nil else { return nil }
        let authority = parts.percentEncodedHost.map { "//" + $0 } ?? ""
        let address = Array(("file:" + authority + parts.percentEncodedPath).utf8)
        var path = [UInt8](repeating: 0, count: address.count)
        let count = loom_file_path(address, address.count, &path, path.count)
        return count > 0 ? String(decoding: path.prefix(count), as: UTF8.self) : nil
    }

    public var pasteboardItems: [PlatformPasteboardItem] {
        let (types, files) = itemContents()
        if !files.isEmpty { return files.map { PlatformPasteboardItem(types: types, fileURL: $0) } }
        return types.isEmpty ? [] : [PlatformPasteboardItem(types: types, fileURL: nil)]
    }

    public func availableType(from types: [PlatformPasteboardType]) -> PlatformPasteboardType? {
        guard !types.isEmpty else { return nil }
        let packed = Self.pack(types.map(\.rawValue))
        let index = Int(loom_pasteboard_query_bytes(packed, packed.count, nil).available)
        return index >= 0 && index < types.count ? types[index] : nil
    }

    public func string(forType type: PlatformPasteboardType) -> String? {
        read(type, text: true).map { String(decoding: $0, as: UTF8.self) }
    }

    public func data(forType type: PlatformPasteboardType) -> Data? { read(type, text: false) }

    public func declareTypes(_ types: [PlatformPasteboardType]) -> Int {
        let packed = Self.pack(types.map(\.rawValue))
        return Self.finish { Int(loom_pasteboard_declare_bytes(packed, packed.count, true)) } ?? changeCount
    }

    public func addTypes(_ types: [PlatformPasteboardType]) -> Int {
        let packed = Self.pack(types.map(\.rawValue))
        return Self.finish { Int(loom_pasteboard_declare_bytes(packed, packed.count, false)) } ?? changeCount
    }

    public func setData(_ data: Data?, forType type: PlatformPasteboardType) -> Bool {
        let bytes = data.map { [UInt8]($0) } ?? []
        return Self.finish { loom_pasteboard_set_bytes(type.rawValue, data != nil, bytes, bytes.count) } == true
    }

    public func copyImage(_ image: PlatformImage) -> Bool { write(fileURLs: [], images: [image]) }

    public func write(fileURLs: [URL], images: [PlatformImage]) -> Bool {
        let publish = prepareWrite(fileURLs: fileURLs, images: images)
        return publish()
    }

    public func prepareWrite(fileURLs: [URL], images: [PlatformImage]) -> () -> Bool {
        let files = fileURLs.filter(\.isFileURL)
        let encoded = images.first.flatMap(Self.png)
        guard !files.isEmpty || encoded != nil else { return { false } }
        let packedFiles = Self.pack(files: files)
        let pngBytes = encoded.map { [UInt8]($0) } ?? []
        return { Self.finish { loom_pasteboard_write_bytes(packedFiles, packedFiles.count, pngBytes, pngBytes.count) } == true }
    }

    private func read(_ type: PlatformPasteboardType, text: Bool) -> Data? {
        Self.calls.withLock {
            Self.received = nil
            return Self.finish { loom_pasteboard_read(type.rawValue, text) { HostPasteboard.store($0) } } == true ? Self.received : nil
        }
    }

    private func itemContents() -> (types: [PlatformPasteboardType], files: [URL]) {
        let raw = Self.calls.withLock { () -> Data? in
            Self.received = nil
            _ = Self.finish { loom_pasteboard_query_bytes(nil, 0) { HostPasteboard.store($0) } }
            return Self.received
        }
        guard let raw else { return ([], []) }
        return Self.unpackItems([UInt8](raw))
    }

    private static func finish<T>(_ call: () -> T) -> T? {
        #if os(Windows)
        var result: T?
        while Int(loom_pasteboard_turn(Task.isCancelled)) == LOOM_PASTEBOARD_TRY { result = call() }
        return result
        #else
        return call()
        #endif
    }

    private static func store(_ bytes: LoomPasteboardBytes) {
        received = bytes.length == 0 ? Data() : Data(bytes: bytes.data, count: bytes.length)
    }

    private static func appendLength(_ count: Int, to out: inout [UInt8]) {
        let n = UInt32(count)
        out.append(contentsOf: [UInt8(n & 255), UInt8((n >> 8) & 255), UInt8((n >> 16) & 255), UInt8(n >> 24)])
    }

    private static func pack(_ strings: [String]) -> [UInt8] {
        strings.reduce(into: []) { out, text in
            let utf8 = Array(text.utf8)
            appendLength(utf8.count, to: &out)
            out.append(contentsOf: utf8)
        }
    }

    private static func pack(files: [URL]) -> [UInt8] {
        files.reduce(into: []) { out, url in
            #if os(Windows)
            let utf8 = Array((windowsPath(url) ?? url.path).utf8)
            #else
            let utf8 = Array(url.path.utf8)
            #endif
            out.append(url.hasDirectoryPath ? 1 : 0)
            appendLength(utf8.count, to: &out)
            out.append(contentsOf: utf8)
        }
    }

    private static func unpackItems(_ bytes: [UInt8]) -> ([PlatformPasteboardType], [URL]) {
        var offset = 0
        func readCount() -> Int? {
            guard offset + 4 <= bytes.count else { return nil }
            let n = UInt32(bytes[offset]) | (UInt32(bytes[offset + 1]) << 8) | (UInt32(bytes[offset + 2]) << 16) | (UInt32(bytes[offset + 3]) << 24)
            offset += 4
            return Int(n)
        }
        func readString() -> String? {
            guard let length = readCount(), offset + length <= bytes.count else { return nil }
            let text = String(decoding: bytes[offset..<(offset + length)], as: UTF8.self)
            offset += length
            return text
        }
        guard let typeCount = readCount() else { return ([], []) }
        var types: [PlatformPasteboardType] = []
        types.reserveCapacity(typeCount)
        for _ in 0..<typeCount {
            guard let name = readString() else { return (types, []) }
            types.append(PlatformPasteboardType(name))
        }
        guard let fileCount = readCount() else { return (types, []) }
        var files: [URL] = []
        files.reserveCapacity(fileCount)
        for _ in 0..<fileCount {
            guard offset < bytes.count else { return (types, files) }
            let isDirectory = bytes[offset] != 0
            offset += 1
            guard let path = readString() else { return (types, files) }
            files.append(URL(fileURLWithPath: path, isDirectory: isDirectory))
        }
        return (types, files)
    }
}
#endif
