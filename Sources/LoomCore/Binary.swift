import CLoomBridge
import LoomBridge
import Foundation

public struct DecodeError: Error, CustomStringConvertible {
    public let message: String
    public let offset: Int
    public init(message: String, offset: Int) {
        self.message = message
        self.offset = offset
    }
    public var description: String { "loom decode error at \(offset): \(message)" }
}

public struct DecodeLimits {
    public var maxBytes = 16 << 20
    public var maxNodes = 200_000
    public var maxExprs = 200_000
    public var maxStrings = 200_000
    public var maxCollection = 100_000
    public var maxDepth = 64
    public var maxShapes = 16_384
    public var vectors = VectorLimits.app
    public init() {}

    public static let bundled: DecodeLimits = {
        var limits = DecodeLimits()
        limits.maxDepth = 128
        return limits
    }()
}

extension Document {
    public func encoded() -> Data { Data(page) }

    public init(data: Data, limits: DecodeLimits = DecodeLimits()) throws {
        guard data.count <= limits.maxBytes else { throw DecodeError(message: "too large", offset: 0) }
        let bytes = [UInt8](data)
        var tables = try DocumentTables(loom_document_validate(bytes, bytes.count, limits.read, LoomVectorLimits(limits.vectors), false, nil, 0), bytes)
        tables.strings = tables.items { $0.text() }
        self.bytes = bytes
        title = tables.string()
        state = tables.items { StateSlot(name: $0.string(), initial: $0.value()) }
        slotIndex = state.count > 12 ? Dictionary(state.enumerated().map { ($1.name, $0) }, uniquingKeysWith: { first, _ in first }) : nil
        functions = tables.items { $0.string() }
        root = tables.index()
        nodeFacts = LoomNodeFacts()
        let nodes = tables.count()
        handlers = tables.items { Handler(name: $0.string(), parameters: $0.count(), action: $0.index()) }
        sources = tables.items { Source(slot: $0.index(), function: $0.index(), args: $0.items { $0.index() }) }
        if case let .record(record) = tables.value() { meta = record } else { meta = LoomRecord() }
        var offset = tables.count(), vectors: [LoomVector] = []
        for _ in 0..<tables.count() {
            let result = try LoomVector.decode(bytes, from: offset, limits: limits.vectors, checked: false)
            vectors.append(result.vector)
            offset = result.end
        }
        self.vectors = vectors
        tables.read(nodeFacts, nodes: nodes, slots: state.count)
    }

    var names: LoomPageNames {
        memoized("names") {
            let limits = DecodeLimits.bundled
            var tables = try? DocumentTables(loom_document_validate(bytes, bytes.count, limits.read, LoomVectorLimits(limits.vectors), true, nil, 0), bytes)
            return tables?.names() ?? LoomPageNames()
        }
    }

    var page: [UInt8] {
        guard isEdited else { return bytes }
        return memoized("page") {
            let limits = DecodeLimits.bundled, edits = LoomRustPacket(.list([.string(title), .record(meta)])).bytes
            let page = loom_document_validate(bytes, bytes.count, limits.read, LoomVectorLimits(limits.vectors), false, edits, edits.count)
            return page.failed ? [] : (try? page.output.bytes()) ?? []
        }
    }
}

private extension DecodeLimits {
    var read: LoomReadLimits {
        LoomReadLimits(bytes: maxBytes, nodes: Int64(maxNodes), expressions: Int64(maxExprs), strings: Int64(maxStrings),
                       collection: Int64(maxCollection), shapes: Int64(maxShapes), depth: max(0, maxDepth))
    }
}

private struct DocumentTables {
    let bytes: [UInt8]
    let words: [UInt32]
    var at = 0
    var strings: [String] = []
    var shapes: [LoomShape] = []

    init(_ result: LoomBinaryRead, _ bytes: [UInt8]) throws {
        if result.failed {
            throw DecodeError(message: String(decoding: try result.output.bytes(), as: UTF8.self), offset: result.offset)
        }
        self.bytes = bytes
        words = try result.output.numbers()
    }

    @inline(__always) mutating func word() -> UInt32 {
        defer { at += 1 }
        return words[at]
    }

    mutating func index() -> Int32 { Int32(bitPattern: word()) }
    mutating func count() -> Int { Int(word()) }
    mutating func string() -> String { strings[count()] }

    mutating func text() -> String {
        let start = count(), length = count()
        return String(decoding: bytes[start..<start + length], as: UTF8.self)
    }

    mutating func packed() -> String {
        let length = count()
        let text = (0..<length).map { UInt8(truncatingIfNeeded: words[at + $0 / 4] >> (8 * ($0 % 4))) }
        at += (length + 3) / 4
        return String(decoding: text, as: UTF8.self)
    }

    mutating func known() -> String? {
        let isKnown = word() != 0, text = packed()
        return isKnown ? text : nil
    }

    mutating func names() -> LoomPageNames {
        LoomPageNames(images: items { $0.packed() }, screens: items { $0.packed() }, ids: items { $0.packed() }, roles: items { $0.packed() },
                      events: items { ($0.packed(), $0.count()) }, calls: items { ($0.count(), $0.known()) }, sourceCalls: items { ($0.count(), $0.known()) },
                      fields: items { $0.packed() }, soleEvents: items { $0.known() })
    }

    mutating func items<T>(_ read: (inout Self) -> T) -> [T] {
        let n = count()
        var values: [T] = []
        values.reserveCapacity(n)
        for _ in 0..<n { values.append(read(&self)) }
        return values
    }

    mutating func value() -> Value {
        switch word() {
        case 0: return .null
        case 1: return .bool(false)
        case 2: return .bool(true)
        case 3: return .int(Int(Int64(bitPattern: UInt64(word()) | UInt64(word()) << 32)))
        case 4: return .double(Double(bitPattern: UInt64(word()) | UInt64(word()) << 32))
        case 5: return .string(string())
        case 6: return .list(items { $0.value() })
        default:
            let id = count()
            if id == shapes.count {
                let keys = items { $0.string() }
                shapes.append(LoomShape.of(sorted: keys))
            }
            let shape = shapes[id]
            var values: [Value] = []
            values.reserveCapacity(shape.count)
            for _ in 0..<shape.count { values.append(value()) }
            return .record(LoomRecord(shape: shape, values: values))
        }
    }

    mutating func read(_ facts: LoomNodeFacts, nodes: Int, slots: Int) {
        facts.flags = (0..<nodes).map { _ in word() }
        facts.secrets = Set((0..<slots).filter { _ in word() != 0 })
        let used = word()
        if used != .max { facts.uses = (0..<Int(used)).map { _ in (count(), UInt8(truncatingIfNeeded: word())) } }
        facts.kinds = UInt64(word()) | UInt64(word()) << 32
        facts.properties = (0..<Int(LOOM_PROPERTY_WORDS)).map { _ in word() }
        facts.features = items { LoomEngineFeature(version: $0.packed(), name: $0.packed()) }
        let page = word()
        (facts.readsImageSizes, facts.waits) = (page & UInt32(LOOM_PAGE_READS_IMAGE_SIZES) != 0, page & UInt32(LOOM_PAGE_WAITS) != 0)
        (facts.expressions, facts.actions) = (count(), count())
        facts.exclusive = items { $0.count() }
        facts.opening = items { ($0.string(), $0.count()) }
        let plan = word(), tables = count(), start = count(), end = count()
        if plan != .max { facts.plan = Int(plan) }
        if plan != .max || !facts.opening.isEmpty { facts.program = Array(bytes[..<tables] + bytes[start..<end]) }
    }
}
