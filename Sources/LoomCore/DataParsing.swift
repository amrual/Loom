import CLoomBridge
import Foundation
import LoomBridge

public enum LoomJSON {
    static let byteLimit = 65_536
    static let depthLimit = 24
    static let nodeLimit = 8_192

    package static func parse(_ text: String) -> Value? {
        guard text.utf8.count <= byteLimit else { return nil }
        return decodeUTF8(Data(text.utf8), maxBytes: byteLimit, maxNodes: nodeLimit, maxDepth: depthLimit)
    }

    public static func decodeUTF8(_ bytes: Data, maxBytes: Int, maxNodes: Int, maxDepth: Int = 24, uniqueKeys: Bool = false, strict: Bool = false) -> Value? {
        guard bytes.count <= maxBytes, let packet = try? loom_wire_bytes_json([UInt8](bytes), bytes.count, maxNodes, maxDepth, uniqueKeys, strict).bytes() else { return nil }
        var reader = LoomRustReader(packet)
        return reader.document()
    }

    package static func fixtureReply(_ value: Value) -> [UInt8]? {
        var budget = LoomJSONBudget(bytes: byteLimit, nodes: nodeLimit)
        return budget.admits(value, depth: depthLimit) ? LoomRustPacket(value).bytes : nil
    }

    public static func boundedObject(_ value: Value) -> Any? {
        var budget = LoomJSONBudget(bytes: 256 * 1024, nodes: 32768)
        return budget.admits(value, depth: depthLimit) ? object(value) : nil
    }

    private static func object(_ value: Value) -> Any {
        switch value {
        case .null, .spans: return NSNull()
        case let .bool(value): return value
        case let .int(value): return value
        case let .double(value): return value
        case let .string(value): return value
        case let .list(items): return items.map(object)
        case let .record(fields):
            var result: [String: Any] = [:]
            for (key, item) in fields { result[key] = object(item) }
            return result
        }
    }
}

struct LoomJSONBudget {
    private var nodes: Int
    private var remaining: Int

    init(bytes: Int, nodes: Int) {
        remaining = bytes
        self.nodes = nodes
    }

    mutating func admits(_ value: Value, depth: Int) -> Bool {
        guard depth >= 0, nodes > 0, remaining > 0 else { return false }
        nodes -= 1
        remaining -= 1
        switch value {
        case .null, .bool, .int: return true
        case let .double(value): return value.isFinite
        case let .string(value):
            remaining -= value.utf8.count
            return remaining >= 0
        case let .list(items):
            guard depth > 0, items.count <= nodes else { return false }
            for item in items {
                guard admits(item, depth: depth - 1) else { return false }
            }
            return true
        case let .record(record):
            guard depth > 0, record.count <= nodes else { return false }
            for (key, item) in record {
                remaining -= key.utf8.count
                guard admits(item, depth: depth - 1) else { return false }
            }
            return true
        case .spans: return false
        }
    }
}

package enum LoomDate {
    static let utc = TimeZone(secondsFromGMT: 0) ?? .current

    static func zone(_ value: Value) -> TimeZone? {
        if value.isNull { return utc }
        guard let name = value.asString, let zone = TimeZone(identifier: name),
              abs(zone.secondsFromGMT()) < 54_000 else { return nil }
        return zone
    }
}
