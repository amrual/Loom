import CLoomBridge
import Foundation
import LoomBridge
import LoomWireBytes

public indirect enum LoomAssetValue: Equatable {
    case null
    case bool(Bool)
    case int(Int)
    case double(Double)
    case string(String)
    case list([LoomAssetValue])
    case record([String: LoomAssetValue])

    public var foundationObject: Any {
        switch self {
        case .null: return NSNull()
        case let .bool(value): return value
        case let .int(value): return value
        case let .double(value): return value
        case let .string(value): return value
        case let .list(values): return values.map(\.foundationObject)
        case let .record(values): return values.mapValues(\.foundationObject)
        }
    }
}

public enum LoomAssetValuePayload {
    public struct Limits {
        public let inputBytes: Int
        public let nodes: Int
        public let depth: Int

        public var replyBytes: Int { 16 + nodes * 32 + inputBytes }
        package var bridged: LoomAssetLimits { LoomAssetLimits(input_bytes: inputBytes, nodes: nodes, depth: depth) }

        public static let json = Limits(inputBytes: 64 << 10, nodes: 8192, depth: 24)
        public static let pluginMetadata = Limits(inputBytes: 2 << 20, nodes: 65_536, depth: 24)
        public static let storeRegistry = Limits(inputBytes: 4 << 20, nodes: 100_000, depth: 16)
        public static let storeBlob = Limits(inputBytes: (4 << 20) + (64 << 10), nodes: 500_001, depth: 17)
        public static let widgetState = Limits(inputBytes: 16 << 10, nodes: 4097, depth: 17)
        public static let widgetCallback = Limits(inputBytes: 1 << 20, nodes: 16_384, depth: 24)
        public static let widgetRenderMessage = Limits(inputBytes: 4 << 20, nodes: 65_536, depth: 24)
        public static let localWidgetStorage = Limits(inputBytes: 512 << 10, nodes: (512 << 10) + 2, depth: 1)
    }

    public enum Failure: Error {
        case malformed
    }

    private enum Tag: UInt32 {
        case null
        case no
        case yes
        case int
        case double
        case string
        case list
        case record
    }

    private static let magic: UInt32 = 0x3156_414c
    private static let nodeWords = 5
    private static let edgeWords = 3

    public static func encode(_ value: LoomAssetValue, limits: Limits) throws -> Data {
        var encoder = Encoder(limits: limits)
        _ = try encoder.append(value, depth: 0)

        let header = [magic, UInt32(encoder.nodeCount), UInt32(encoder.edgeCount), UInt32(encoder.pool.count)]
        var out = Data(capacity: 16 + (encoder.nodes.count + encoder.edges.count) * 4 + encoder.pool.count)
        for words in [header, encoder.nodes, encoder.edges] { LoomWireBytes.appendWords(words, to: &out) }
        out.append(contentsOf: encoder.pool)
        return out
    }

    public static func decode(_ data: Data, limits: Limits) throws -> LoomAssetValue {
        guard loom_asset_values_check([UInt8](data), data.count, limits.bridged) else { throw Failure.malformed }
        let body = data.startIndex + 16
        let count = Int(LoomWireBytes.word(data, at: data.startIndex + 4, as: UInt32.self))
        let poolStart = data.endIndex - Int(LoomWireBytes.word(data, at: data.startIndex + 12, as: UInt32.self))
        let words = LoomWireBytes.words32(data, in: body..<poolStart)
        return try Decoder(words: words, edges: count * nodeWords, pool: [UInt8](data[poolStart...])).value(at: count - 1)
    }

    private struct Decoder {
        let words: [UInt32]
        let edges: Int
        let pool: [UInt8]

        func value(at index: Int) throws -> LoomAssetValue {
            let node = index * nodeWords
            guard let tag = Tag(rawValue: words[node]) else { throw Failure.malformed }
            let (first, size) = (Int(words[node + 1]), Int(words[node + 2]))
            let bits = UInt64(words[node + 3]) | UInt64(words[node + 4]) << 32
            switch tag {
            case .null: return .null
            case .no, .yes: return .bool(tag == .yes)
            case .int:
                guard let integer = Int(exactly: Int64(bitPattern: bits)) else { throw Failure.malformed }
                return .int(integer)
            case .double: return .double(Double(bitPattern: bits))
            case .string: return .string(string(first, size))
            case .list: return .list(try (first..<(first + size)).map { try value(at: Int(words[edges + $0 * edgeWords])) })
            case .record:
                var record = [String: LoomAssetValue](minimumCapacity: size)
                for entry in first..<(first + size) {
                    let edge = edges + entry * edgeWords
                    let key = string(Int(words[edge + 1]), Int(words[edge + 2]))
                    guard record.updateValue(try value(at: Int(words[edge])), forKey: key) == nil else { throw Failure.malformed }
                }
                return .record(record)
            }
        }

        private func string(_ start: Int, _ size: Int) -> String {
            String(decoding: pool[start..<(start + size)], as: UTF8.self)
        }
    }

    private struct Encoder {
        let limits: Limits
        var nodes: [UInt32] = []
        var edges: [UInt32] = []
        var pool: [UInt8] = []
        var remaining: Int
        var nodeCount: Int { nodes.count / nodeWords }
        var edgeCount: Int { edges.count / edgeWords }

        init(limits: Limits) {
            self.limits = limits
            remaining = limits.nodes
        }

        mutating func append(_ value: LoomAssetValue, depth: Int) throws -> Int {
            guard depth <= limits.depth, remaining > 0 else { throw Failure.malformed }
            remaining -= 1
            switch value {
            case .null: return node(.null)
            case let .bool(value): return node(value ? .yes : .no)
            case let .int(value): return node(.int, bits: UInt64(bitPattern: Int64(value)))
            case let .double(value):
                guard value.isFinite else { throw Failure.malformed }
                return node(.double, bits: value.bitPattern)
            case let .string(value):
                let location = try string(value)
                return node(.string, first: location.offset, count: location.count)
            case let .list(values):
                guard values.count <= remaining else { throw Failure.malformed }
                let children = try values.map { try append($0, depth: depth + 1) }
                let start = edgeCount
                for child in children { edge(child, keyStart: 0, keyCount: 0) }
                return node(.list, first: start, count: children.count)
            case let .record(values):
                guard values.count <= remaining else { throw Failure.malformed }
                let keys = values.keys.sorted()
                let children = try keys.map { key in
                    guard let value = values[key] else { throw Failure.malformed }
                    return try append(value, depth: depth + 1)
                }
                let start = edgeCount
                for (key, child) in zip(keys, children) {
                    let location = try string(key)
                    edge(child, keyStart: location.offset, keyCount: location.count)
                }
                return node(.record, first: start, count: children.count)
            }
        }

        mutating func string(_ text: String) throws -> (offset: Int, count: Int) {
            let count = text.utf8.count
            let offset = pool.count
            guard count <= limits.inputBytes - offset else { throw Failure.malformed }
            pool.append(contentsOf: text.utf8)
            return (offset, count)
        }

        mutating func node(_ tag: Tag, first: Int = 0, count: Int = 0, bits: UInt64 = 0) -> Int {
            let index = nodeCount
            nodes += [tag.rawValue, UInt32(first), UInt32(count), UInt32(truncatingIfNeeded: bits), UInt32(bits >> 32)]
            return index
        }

        mutating func edge(_ child: Int, keyStart: Int, keyCount: Int) {
            edges += [UInt32(child), UInt32(keyStart), UInt32(keyCount)]
        }
    }
}
