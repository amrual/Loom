import CLoomHost
import Foundation
import HostInput
import PlatformLinux
import PlatformServices

public final class HostClipboardBus: DesktopClipboardBus {
    private static let lock = NSLock()
    private static let calls = NSLock()
    private static var connected: HostClipboardBus?
    private static var found: [String] = []

    private let observers = HostEventObservers<[String]>()

    private init() {}

    public static func connect() -> HostClipboardBus? {
        lock.withLock {
            if let connected { return connected }
            signal(SIGPIPE, SIG_IGN)
            guard loom_pasteboard_connect({ formats in HostClipboardBus.current?.observers.notify(HostClipboardBus.list(String(cString: formats))) }) else { return nil }
            connected = HostClipboardBus()
            return connected
        }
    }

    public static func png(_ image: PlatformImage) -> Data? {
        guard let pixels = image.pixels?.premultipliedRGBA, let width = UInt32(exactly: image.width), let height = UInt32(exactly: image.height) else { return nil }
        return calls.withLock { result(loom_pasteboard_encode(width, height, [UInt8](pixels), pixels.count)) }
    }

    public var formats: [String] {
        Self.calls.withLock {
            Self.found = []
            loom_pasteboard_formats { HostClipboardBus.found = HostClipboardBus.list(String(cString: $0)) }
            return Self.found
        }
    }

    public func observeOtherOwners(_ handler: @escaping ([String]) -> Void) -> PlatformObservation {
        observers.add(handler)
    }

    public func read(_ format: String, limit: Int) -> Data? {
        Self.calls.withLock { Self.result(loom_pasteboard_read(format, limit)) }
    }

    public func offer(_ contents: [DesktopClipboardContent]) -> Bool {
        Self.calls.withLock {
            for content in contents { loom_pasteboard_give(content.format, [UInt8](content.data), content.data.count) }
            return loom_pasteboard_offer()
        }
    }

    public func release() { _ = offer([]) }

    private static var current: HostClipboardBus? { lock.withLock { connected } }

    private static func list(_ formats: String) -> [String] {
        formats.split(separator: "\n").map(String.init)
    }

    private static func result(_ size: Int64) -> Data? {
        guard let size = Int(exactly: size), size >= 0 else { return nil }
        var bytes = [UInt8](repeating: 0, count: size)
        return loom_pasteboard_take(&bytes, size) ? Data(bytes) : nil
    }
}
