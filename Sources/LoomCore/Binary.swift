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
    fileprivate var retainsBinary = false
    public init() {}

    public static let bundled: DecodeLimits = {
        var limits = DecodeLimits()
        limits.retainsBinary = true
        limits.maxDepth = 128
        return limits
    }()
}

struct Writer {
    private struct UnicodeKey: Hashable {
        let text: String

        static func == (lhs: Self, rhs: Self) -> Bool {
            #if canImport(ObjectiveC)
            return (lhs.text as NSString).isEqual(to: rhs.text)
            #else
            return lhs.text.utf8.elementsEqual(rhs.text.utf8)
            #endif
        }

        func hash(into hasher: inout Hasher) {
            var digest: UInt64 = 0xcbf29ce484222325
            for byte in text.utf8 {
                digest = (digest ^ UInt64(byte)) &* 0x100000001b3
            }
            hasher.combine(digest)
        }
    }

    var bytes: [UInt8] = []
    private var asciiStrings: [String: Int] = [:]
    private var unicodeStrings: [UnicodeKey: Int] = [:]
    var stringList: [String] = []
    private var shapes: [ObjectIdentifier: Int] = [:]
    private var lastShape: (ObjectIdentifier, Int)?
    var shapeKeyIndices: [[Int]] = []
    var features: UInt16 = 0

    mutating func u8(_ v: UInt8) { bytes.append(v) }

    mutating func propKey(_ key: PropKey) -> UInt8 {
        let raw = key.rawValue
        u8(UInt8(truncatingIfNeeded: raw))
        let high = UInt8(truncatingIfNeeded: raw >> 8)
        if high != 0 { features |= 1 << 9 }
        return high << PropKey.valueTagBits
    }

    private static func store(_ text: String, index: inout Int, in list: inout [String]) -> Int {
        if index < 0 {
            index = list.count
            list.append(text)
        }
        return index
    }

    mutating func intern(_ s: String) -> Int {
        if s.utf8.count == s.utf16.count {
            if let last = stringList.last, last.utf8.count == s.utf8.count && last == s { return stringList.count - 1 }
            return Self.store(s, index: &asciiStrings[s, default: -1], in: &stringList)
        }
        return Self.store(s, index: &unicodeStrings[UnicodeKey(text: s), default: -1], in: &stringList)
    }

    mutating func shape(_ s: LoomShape) {
        let key = ObjectIdentifier(s)
        if let lastShape, lastShape.0 == key { uint(lastShape.1); return }
        let index = shapes[key] ?? shapeKeyIndices.count
        if index == shapeKeyIndices.count {
            let indices = s.keys.map { intern($0) }
            shapeKeyIndices.append(indices)
            shapes[key] = index
        }
        lastShape = (key, index)
        uint(index)
    }

    mutating func varint(_ v: UInt64) {
        var v = v
        while v >= 0x80 {
            bytes.append(UInt8(v & 0x7f) | 0x80)
            v >>= 7
        }
        bytes.append(UInt8(v))
    }

    private(set) var hasNegativeIndex = false
    mutating func uint(_ v: Int) {
        if v < 0 { hasNegativeIndex = true; u8(0) } else { varint(UInt64(v)) }
    }
    mutating func sint(_ v: Int) { varint(UInt64(bitPattern: Int64((v << 1) ^ (v >> 63)))) }

    mutating func string(_ s: String) {
        uint(intern(s))
    }

    mutating func double(_ d: Double) {
        let bits = d.bitPattern
        for i in 0..<8 { bytes.append(UInt8(truncatingIfNeeded: bits >> (UInt64(i) * 8))) }
    }

    mutating func value(_ v: Value) {
        switch v {
        case .null: u8(0)
        case let .bool(b): u8(b ? 2 : 1)
        case let .int(i): u8(3); sint(i)
        case let .double(d): u8(4); double(d)
        case let .string(s): u8(5); string(s)
        case let .list(l):
            u8(6); uint(l.count)
            for e in l { value(e) }
        case let .record(r):
            if r.isEmpty {
                u8(7); uint(0)
            } else {
                u8(8); shape(r.shape)
                for v in r.values { value(v) }
            }
        case let .spans(s):
            value(s.asValueList())
        }
    }
}

extension Document {
    public func encoded() -> Data {
        var body = Writer()
        body.bytes.reserveCapacity(actions.count * 16 + nodes.count * 8)
        body.string(title)
        body.uint(state.count)
        for s in state { body.string(s.name); body.value(s.initial) }
        body.uint(functions.count)
        for f in functions { body.string(f) }
        Self.encode(exprs, &body)
        body.uint(actions.count)
        for a in actions { body.features |= (a.wireTags & (1 << 16) != 0 ? 1 << 8 : 0) | (a.wireTags & ((1 << 12) | (1 << 13)) != 0 ? 1 << 7 : 0); Self.encode(a.ops, &body) }
        body.uint(nodes.count)
        for n in nodes {
            body.u8(n.kind.rawValue)
            body.u8(n.locals)
            body.uint(n.props.count)
            for p in n.props {
                let keyHigh = body.propKey(p.key)
                switch p.value {
                case let .constant(v): body.u8(keyHigh); body.value(v)
                case let .expr(e): body.u8(keyHigh | 1); body.uint(Int(e))
                case let .binding(s): body.u8(keyHigh | 2); body.uint(Int(s))
                case let .action(a): body.u8(keyHigh | 3); body.uint(Int(a))
                }
            }
            body.uint(n.children.count)
            for c in n.children { body.uint(Int(c)) }
        }
        body.uint(Int(root))
        body.uint(handlers.count)
        for h in handlers { body.string(h.name); body.uint(h.parameters); body.uint(Int(h.action)) }
        body.uint(sources.count)
        for s in sources {
            body.uint(Int(s.slot)); body.uint(Int(s.function)); body.uint(s.args.count)
            for a in s.args { body.uint(Int(a)) }
        }
        body.value(.record(meta))
        body.features |= (hasAsyncActions ? 1 << 7 : 0) | (body.shapeKeyIndices.isEmpty ? 0 : 1 << 6)
        var written = Document.formatVersion
        while written >= 6, written <= 10, body.features & (1 << written) == 0 {
            written -= 1
            if written == 5, vectors.isEmpty { written = 4 }
        }
        if written >= 5 {
            body.uint(vectors.count)
            for v in vectors { body.bytes += v.encoded() }
        }
        if written >= 7 {
            var exclusiveIndices: [Int] = []
            for (i, a) in actions.enumerated() where a.exclusive { exclusiveIndices.append(i) }
            if !exclusiveIndices.isEmpty {
                body.uint(exclusiveIndices.count)
                for i in exclusiveIndices { body.uint(i) }
            }
        }
        return Data(Self.bytes(body, version: written))
    }

    static func expressionBytes(_ exprs: [Expr]) -> [UInt8] {
        var body = Writer()
        encode(exprs, &body)
        return body.hasNegativeIndex ? [] : bytes(body, version: formatVersion)
    }

    private static func encode(_ exprs: [Expr], _ body: inout Writer) {
        body.uint(exprs.count)
        for e in exprs {
            body.uint(e.code.count)
            for i in e.code { Self.encode(i, &body) }
        }
    }

    private static func bytes(_ body: Writer, version written: UInt16) -> [UInt8] {
        var out = Writer()
        out.bytes = Document.magic
        out.u8(UInt8(written & 0xff))
        out.u8(UInt8(written >> 8))
        out.uint(body.stringList.count)
        for s in body.stringList {
            let utf8 = s.utf8
            out.uint(utf8.count)
            out.bytes.append(contentsOf: utf8)
        }
        if written >= 6 {
            out.uint(body.shapeKeyIndices.count)
            for indices in body.shapeKeyIndices {
                out.uint(indices.count)
                for index in indices { out.uint(index) }
            }
        }
        out.bytes += body.bytes
        return out.bytes
    }

    static func encode(_ i: Instr, _ w: inout Writer) {
        switch i {
        case let .push(v): w.u8(0); w.value(v)
        case let .slot(s): w.u8(1); w.uint(Int(s))
        case let .local(l): w.u8(2); w.uint(Int(l))
        case let .field(name): w.u8(3); w.string(name)
        case .index: w.u8(4)
        case let .unary(op): w.u8(5); w.u8(op.rawValue)
        case let .binary(op): w.u8(6); w.u8(op.rawValue)
        case let .jump(t): w.u8(7); w.uint(Int(t))
        case let .jumpIfFalse(t): w.u8(8); w.uint(Int(t))
        case let .shortCircuit(op, t): w.features |= 1 << 10; w.u8(18); w.u8(op.rawValue); w.uint(Int(t))
        case let .call(fn, argc): w.features |= fn.rawValue >= 62 ? (1 << 8) | (1 << 7) : fn.rawValue >= 41 ? 1 << 7 : 0; w.u8(9); w.u8(fn.rawValue); w.u8(argc)
        case let .host(index, argc): w.u8(13); w.uint(Int(index)); w.u8(argc)
        case let .apply(f, argc): w.u8(14); w.uint(Int(f)); w.u8(argc)
        case let .each(op, f, base): if op.rawValue == 12 { w.features |= 1 << 7 }; w.u8(15); w.u8(op.rawValue); w.uint(Int(f)); w.u8(base)
        case let .frame(n): w.features |= 1 << 8; w.u8(16); w.u8(n)
        case let .store(l): w.features |= 1 << 8; w.u8(17); w.u8(l)
        case let .concat(n): w.u8(10); w.uint(Int(n))
        case let .makeList(n): w.u8(11); w.uint(Int(n))
        case let .makeRecord(literal):
            w.u8(12); w.uint(literal.keys.count)
            for k in literal.keys { w.string(k) }
        }
    }

    static func encode(_ ops: [ActionOp], _ w: inout Writer) {
        w.uint(ops.count)
        for op in ops {
            w.u8(op.wireTag)
            switch op {
            case let .set(s, e): w.uint(Int(s)); w.uint(Int(e))
            case let .append(s, e): w.uint(Int(s)); w.uint(Int(e))
            case let .remove(s, e): w.uint(Int(s)); w.uint(Int(e))
            case let .toggle(s): w.uint(Int(s))
            case let .emit(name, args):
                w.string(name); w.uint(args.count)
                for a in args { w.uint(Int(a)) }
            case let .setField(s, i, f, e): w.uint(Int(s)); w.uint(Int(i)); w.string(f); w.uint(Int(e))
            case let .animate(d, inner): w.uint(Int(d)); encode(inner, &w)
            case let .ifElse(c, t, o): w.uint(Int(c)); encode(t, &w); encode(o, &w)
            case let .host(f, args):
                w.uint(Int(f)); w.uint(args.count)
                for a in args { w.uint(Int(a)) }
            case let .bind(e): w.uint(Int(e))
            case let .setLocal(i, e): w.uint(Int(i)); w.uint(Int(e))
            case let .setIndex(s, i, e): w.uint(Int(s)); w.uint(Int(i)); w.uint(Int(e))
            case let .timer(kind, key, delay, target, inner):
                w.u8(kind.rawValue); w.uint(Int(delay))
                if let key { w.uint(Int(key) + 1) } else { w.uint(0) }
                switch target {
                case .discard: w.u8(0)
                case .bind: w.u8(1)
                case let .local(index): w.u8(2); w.uint(Int(index))
                case let .state(index): w.u8(3); w.uint(Int(index))
                }
                encode(inner, &w)
            case let .cancelTimer(expr):
                w.uint(Int(expr))
            case let .awaitHost(f, args, timeout, resultLocal, resume, catchLocal, onError):
                w.uint(Int(f))
                w.uint(args.count)
                for a in args { w.uint(Int(a)) }
                for index in [timeout, resultLocal, resume, catchLocal, onError] { w.uint(index < 0 ? 0 : Int(index) + 1) }
            case let .jump(target):
                w.uint(Int(target))
            case let .awaitGroup(race, branches, timeout, resultLocal, resume, catchLocal, onError):
                w.u8(race ? 1 : 0); w.uint(branches.count)
                for branch in branches {
                    w.uint(Int(branch.function)); w.uint(branch.args.count)
                    for arg in branch.args { w.uint(Int(arg)) }
                }
                for index in [timeout, resultLocal, resume, catchLocal, onError] { w.uint(index < 0 ? 0 : Int(index) + 1) }
            }
        }
    }

    public init(data: Data, limits: DecodeLimits = DecodeLimits()) throws {
        guard data.count <= limits.maxBytes else { throw DecodeError(message: "too large", offset: 0) }
        let bytes = [UInt8](data)
        var tables = try DocumentTables(loom_document_validate(bytes, bytes.count, limits.read, LoomVectorLimits(limits.vectors), false), bytes, limits)
        tables.strings = tables.items { $0.text() }
        self = try tables.document()
    }

    var names: LoomPageNames {
        memoized("names") {
            let bytes = bundledBytes ?? [UInt8](encoded()), limits = DecodeLimits.bundled
            var tables = try? DocumentTables(loom_document_validate(bytes, bytes.count, limits.read, LoomVectorLimits(limits.vectors), true), bytes, limits)
            return tables?.names() ?? LoomPageNames()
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
    let limits: DecodeLimits
    let words: [UInt32]
    var at = 0
    var strings: [String] = []
    var shapes: [LoomShape] = []
    var literals: [LoomRecordLiteral] = []

    init(_ result: LoomBinaryRead, _ bytes: [UInt8], _ limits: DecodeLimits) throws {
        if result.failed {
            throw DecodeError(message: String(decoding: try result.output.bytes(), as: UTF8.self), offset: result.offset)
        }
        self.bytes = bytes
        self.limits = limits
        words = try result.output.numbers()
    }

    @inline(__always) mutating func word() -> UInt32 {
        defer { at += 1 }
        return words[at]
    }

    mutating func index() -> Int32 { Int32(bitPattern: word()) }
    mutating func count() -> Int { Int(word()) }
    mutating func byte() -> UInt8 { UInt8(word()) }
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

    mutating func instruction() -> Instr {
        switch word() {
        case 0: return .push(value())
        case 1: return .slot(index())
        case 2: return .local(index())
        case 3: return .field(string())
        case 4: return .index
        case 5: return .unary(UnaryOp(rawValue: byte())!)
        case 6: return .binary(BinaryOp(rawValue: byte())!)
        case 7: return .jump(index())
        case 8: return .jumpIfFalse(index())
        case 9: return .call(Builtin(rawValue: byte())!, byte())
        case 10: return .concat(UInt16(word()))
        case 11: return .makeList(UInt16(word()))
        case 12:
            let id = count()
            if id == literals.count {
                let keys = items { $0.string() }
                literals.append(LoomRecordLiteral(keys))
            }
            return .makeRecord(literals[id])
        case 13: return .host(index(), byte())
        case 14: return .apply(index(), byte())
        case 15: return .each(EachOp(rawValue: byte())!, index(), byte())
        case 16: return .frame(byte())
        case 17: return .store(byte())
        default: return .shortCircuit(BinaryOp(rawValue: byte())!, index())
        }
    }

    mutating func arguments() -> [Int32] { items { $0.index() } }

    mutating func operations() -> [ActionOp] { items { $0.operation() } }

    mutating func operation() -> ActionOp {
        switch word() {
        case 0: return .set(slot: index(), expr: index())
        case 1: return .append(slot: index(), expr: index())
        case 2: return .remove(slot: index(), index: index())
        case 3: return .toggle(slot: index())
        case 4: return .emit(name: string(), args: arguments())
        case 5: return .setField(slot: index(), index: index(), field: string(), expr: index())
        case 6: return .animate(duration: index(), ops: operations())
        case 7: return .ifElse(cond: index(), then: operations(), otherwise: operations())
        case 8: return .host(function: index(), args: arguments())
        case 9: return .bind(expr: index())
        case 10: return .setLocal(index: index(), expr: index())
        case 11: return .setIndex(slot: index(), index: index(), expr: index())
        case 12:
            let kind = LoomTimerKind(rawValue: byte())!, key = index(), delay = index()
            let target: LoomTimerTarget
            switch word() {
            case 0: target = .discard
            case 1: target = .bind
            case 2: target = .local(index())
            default: target = .state(index())
            }
            return .timer(kind: kind, key: key < 0 ? nil : key, delay: delay, target: target, ops: operations())
        case 13: return .cancelTimer(expr: index())
        case 14:
            return .awaitHost(function: index(), args: arguments(), timeout: index(), resultLocal: index(), resume: index(), catchLocal: index(), onError: index())
        case 15: return .jump(action: index())
        default:
            let race = word() != 0
            let branches = items { LoomAwaitBranch(function: $0.index(), args: $0.arguments()) }
            return .awaitGroup(race: race, branches: branches, timeout: index(), resultLocal: index(), resume: index(), catchLocal: index(), onError: index())
        }
    }

    mutating func property() -> Prop {
        let raw = word(), key = PropKey(rawValue: UInt16(truncatingIfNeeded: raw))!
        switch raw >> 16 {
        case 0: return Prop(key, .constant(value()))
        case 1: return Prop(key, .expr(index()))
        case 2: return Prop(key, .binding(index()))
        default: return Prop(key, .action(index()))
        }
    }

    mutating func nodes() -> [Node] {
        let n = count()
        var nodes: [Node] = []
        nodes.reserveCapacity(n)
        for _ in 0..<n {
            let code = word(), shared = words[at]
            let props: [Prop]
            if shared >> 31 != 0 {
                at += 1
                props = nodes[Int(shared & 0x7fff_ffff)].props
            } else {
                props = items { $0.property() }
            }
            let children: NodeChildren
            if words[at] >> 31 != 0 {
                let length = Int(word() & 0xffff)
                children = NodeChildren(run: index(), count: length)
            } else {
                children = NodeChildren(arguments())
            }
            nodes.append(Node(kind: NodeKind(rawValue: UInt8(truncatingIfNeeded: code))!, props: props, children: children, locals: UInt8(code >> 8)))
        }
        return nodes
    }

    mutating func document() throws -> Document {
        let title = string()
        let state = items { StateSlot(name: $0.string(), initial: $0.value()) }
        let functions = items { $0.string() }
        let expressions = items { Expr(code: $0.items { $0.instruction() }) }
        let actions = items { reader in
            let exclusive = reader.word() != 0
            return Action(ops: reader.operations(), exclusive: exclusive)
        }
        let nodes = nodes(), root = index()
        let handlers = items { Handler(name: $0.string(), parameters: $0.count(), action: $0.index()) }
        let sources = items { Source(slot: $0.index(), function: $0.index(), args: $0.arguments()) }
        let meta: LoomRecord
        if case let .record(record) = value() { meta = record } else { meta = LoomRecord() }
        var offset = count(), vectors: [LoomVector] = []
        for _ in 0..<count() {
            let result = try LoomVector.decode(bytes, from: offset, limits: limits.vectors, checked: false)
            vectors.append(result.vector)
            offset = result.end
        }
        let facts = LoomNodeFacts(flags: nodes.map { _ in word() }, secrets: Set(state.indices.filter { _ in word() != 0 }))
        let used = word()
        if used != .max { facts.uses = (0..<Int(used)).map { _ in (count(), UInt8(truncatingIfNeeded: word())) } }
        facts.kinds = UInt64(word()) | UInt64(word()) << 32
        facts.properties = (0..<Int(LOOM_PROPERTY_WORDS)).map { _ in word() }
        facts.features = items { LoomEngineFeature(version: $0.packed(), name: $0.packed()) }
        facts.readsImageSizes = word() & UInt32(LOOM_PAGE_READS_IMAGE_SIZES) != 0
        (facts.expressions, facts.actions) = (count(), count())
        facts.exclusive = items { $0.count() }
        facts.opening = items { ($0.string(), $0.count()) }
        let plan = word(), tables = count(), start = count(), end = count()
        if plan != .max { facts.plan = Int(plan) }
        if plan != .max || !facts.opening.isEmpty { facts.program = Array(bytes[..<tables] + bytes[start..<end]) }
        return Document(title: title, state: state, linked: expressions, actions: actions, nodes: nodes, root: root, functions: functions,
                        handlers: handlers, sources: sources, meta: meta, vectors: vectors, bundledBytes: limits.retainsBinary && bytes.count <= 1 << 20 ? bytes : nil, nodeFacts: facts)
    }
}
