import CLoomBridge
import LoomBridge
import Foundation
import LoomGeometry

public enum NodeKind: UInt8, CaseIterable {
    case vstack = 0
    case hstack = 1
    case zstack = 2
    case text = 3
    case image = 4
    case spacer = 5
    case divider = 6
    case button = 7
    case toggle = 8
    case textField = 9
    case slider = 10
    case progress = 11
    case scroll = 12
    case list = 13
    case grid = 14
    case conditional = 15
    case forEach = 16
    case rect = 17
    case circle = 18
    case group = 19
    case wrap = 20
    case spinner = 21
    case stepSlider = 22
    case media = 23
    case scene3D = 24
    case particles = 25
    case segments = 26
    case fits = 27
    case bind = 28
    case svg = 29
    case hscroll = 30
    case radialProgress = 31
    case infiniteProgress = 32
    case hlist = 33
    case voiceBlob = 34
    case pieChart = 35
    case searchField = 36
    case tokenField = 37
    case fireTimer = 38
    case timePicker = 39
    case colorPicker = 41
    case codeField = 42
    case chart = 43
    case chartPreview = 44
    case chartLegend = 45
    case keyEntry = 47
    case glassWave = 48

    private static let kinds = (UInt8.min...UInt8.max).map(loom_style_kind_flags)
    var traits: UInt16 { Self.kinds[Int(rawValue)] }
    var mirrorsControl: Bool { traits & 128 != 0 }
    public var isTransparent: Bool { traits & 1 != 0 }
    public var isFieldInput: Bool { traits & 2 != 0 }
    public var isScroll: Bool { traits & 4 != 0 }
}

public enum PropKey: UInt16, CaseIterable {
    case text = 0
    case spacing = 1
    case align = 2
    case padding = 3
    case paddingH = 4
    case paddingV = 5
    case paddingTop = 6
    case paddingBottom = 7
    case paddingLeading = 8
    case paddingTrailing = 9
    case width = 10
    case height = 11
    case minWidth = 12
    case maxWidth = 13
    case minHeight = 14
    case maxHeight = 15
    case grow = 16
    case background = 17
    case foreground = 18
    case cornerRadius = 19
    case borderColor = 20
    case borderWidth = 21
    case opacity = 22
    case shadow = 23
    case font = 24
    case fontSize = 25
    case fontWeight = 26
    case lineLimit = 27
    case textAlign = 28
    case image = 29
    case value = 30
    case minValue = 31
    case maxValue = 32
    case placeholder = 33
    case columns = 34
    case onTap = 35
    case onChange = 36
    case binding = 37
    case condition = 38
    case items = 39
    case key = 40
    case hidden = 41
    case clip = 42
    case animation = 43
    case offsetX = 44
    case offsetY = 45
    case scale = 46
    case rotation = 47
    case id = 48
    case accessibilityLabel = 49
    case tint = 50
    case transition = 51
    case aspect = 52
    case monospaced = 53
    case strikethrough = 54
    case underline = 55
    case selectable = 56
    case priority = 57
    case disabled = 58
    case pressColor = 59
    case justify = 60
    case onMenu = 61
    case tapOnPress = 62
    case secure = 63
    case limit = 64
    case steps = 65
    case markers = 66
    case markdown = 67
    case onLink = 68
    case accessibilityRole = 69
    case accessibilityValue = 70
    case accessibilityHelp = 71
    case keyframes = 72
    case matchedGeometry = 73
    case onDrag = 74
    case gradient = 75
    case shadowStyle = 76
    case blur = 77
    case rotation3D = 78
    case mask = 79
    case pathData = 80
    case pressScale = 81
    case particles = 82
    case replicate = 83
    case transform = 84
    case anchor = 85
    case blend = 86
    case backdrop = 87
    case stroke = 88
    case dash = 89
    case lineCap = 90
    case lineJoin = 91
    case fillRule = 92
    case speed = 93
    case timeOffset = 94
    case beginTime = 95
    case scrub = 96
    case maskContent = 97
    case compact = 98
    case pixelCenter = 99
    case margin = 100
    case marginH = 101
    case marginV = 102
    case marginTop = 103
    case marginBottom = 104
    case marginLeading = 105
    case marginTrailing = 106
    case lineHeight = 107
    case lineHeightPoints = 108
    case corners = 109
    case borderSides = 110
    case alignSelf = 111
    case svg = 112
    case rasterize = 113
    case onMove = 114
    case hoverColor = 115
    case pressOpacity = 116
    case onLongPress = 117
    case progress = 118
    case lineWidth = 119
    case twist = 120
    case clockwise = 121
    case cancelIcon = 122
    case iconOffset = 123
    case inset = 124
    case spans = 125
    case contentMode = 126
    case crossfade = 127
    case step = 128
    case accessibilityAction = 129
    case onAccessibilityAction = 130
    case counter = 131
    case counterCount = 132
    case counterKerned = 133
    case counterReversed = 134
    case shader = 135
    case sticky = 136
    case reveal = 137
    case onReveal = 138
    case truncation = 139
    case checkmark = 140
    case cutout = 141
    case badge = 142
    case animated = 143
    case force = 144
    case smoothFonts = 145
    case scaleX = 146
    case scaleY = 147
    case colorAnimation = 148
    case contentTransition = 149
    case hardEdges = 150
    case placeholderLines = 151
    case physics = 152
    case body = 153
    case offTint = 154
    case disabledTint = 155
    case rich = 156
    case onSwipe = 157
    case blobs = 158
    case joint = 159
    case onHover = 160
    case allow = 161
    case scene3d = 162
    case node3d = 163
    case preventsCapture = 164
    case panel3d = 165
    case prefix = 166
    case onRemove = 167
    case hold = 168
    case linear = 169
    case playback = 170
    case onScrub = 171
    case fontDesign = 172
    case roll = 173
    case zIndex = 174
    case suffix = 175
    case moveDisabled = 176
    case hoverImage = 177
    case pressImage = 178
    case hoverTint = 179
    case pressTint = 180
    case cursor = 181
    case backface = 182
    case cube = 183
    case onDrop = 184
    case onDropHover = 185
    case dropKinds = 186
    case ceilShares = 187
    case vertical = 188
    case tooltip = 189
    case pager = 192
    case position = 193
    case onPage = 194
    case rowSpacing = 195
    case minCellWidth = 196
    case cellHeight = 197
    case section = 198
    case glassGroup = 199
    case onDoubleTap = 200
    case aboveNatives = 201
    case knob = 202
    case origin = 203
    case onFocus = 204
    case loading = 205
    case chartType = 206
    case series = 207
    case axisX = 208
    case chartRange = 209
    case chartVisible = 210
    case chartOptions = 211
    case onZoom = 212
    case onZoomOut = 213
    case strikeStyle = 215
    case firstLineIndent = 216
    case loadMore = 217
    case accessibilitySelected = 218
    case game = 219
    case sound = 220
    case audio = 221
    case accessibilityUnclippedFrame = 222
    case onAccessibilityPress = 223
    case overlapping = 224
    case elastic = 225
    case hitThrough = 226
    case stripWheel = 227
    case scrollBinding = 228
    case geometryBinding = 229
    case menuPoint = 230
    case tapPoint = 231
    case onMagnify = 232
    case onRotate = 233
    case onPress = 234
    case onScroll = 235
    case scrollIndicators = 236
    case belowNatives = 237
    case yieldsToControls = 238
    case takesFocus = 239
    case controlled = 240
    case secretField = 241
    case blocksPaging = 242
    case swallowsScroll = 243
    case secretText = 244
    case contentInsets = 245
    case scrollerInsets = 246
    case onLook = 247
    case bendsBottom = 248

    case alphaMorphology = 249

    case pointerTransform = 250

    case sampling = 251
    case pixelSnap = 252
    case dragThreshold = 253
    case focusable = 254
    case onAccessibilityAdjust = 255

    case fontFeatures = 256

    case layoutDirection = 257
    case flipsForRightToLeft = 258

    case busy = 259

    case fit = 260

    case glassSize = 261

    case alignsOverflow = 262

    case onTextAction = 263

    case snapshotSource = 264
    case alongPath = 265
    case longPressDelay = 266

    case onAppear = 267
    case onDisappear = 268

    case embedState = 269

    case symbol = 270
    case kerning = 271
    case glyphRange = 272

    case flightSource = 273
    case flightTarget = 274
    case onFlight = 275

    case changeOf = 276
    case onChangeOf = 277

    case hitShape = 278
    case glassWave = 279
    case holdsFirst = 280
    case grayscale = 281
    case renderingMode = 282
    case greyTint = 283
    case windowPointerPress = 284
    case caretColor = 285
    case secretFormat = 286
    case morphRadius = 287
    case ripple = 288

    case hoverPoint = 289
    case rowHeight = 290
    case contentType = 291
    case rowPin = 292
    case scrollPath = 293
    case onLimit = 294
    case submitKey = 295
    case dragButton = 296, preservesTextSelectionOnPress = 297, selectionOnlyTextMenu = 298

    static let valueTagBits: UInt8 = 2
}

public enum PropValue: Hashable {
    case constant(Value)
    case expr(Int32)
    case binding(Int32)
    case action(Int32)
}

public struct Prop: Hashable {
    public var value: PropValue
    public var key: PropKey
    public init(_ key: PropKey, _ value: PropValue) { self.key = key; self.value = value }
}

public struct NodeChildren: RandomAccessCollection, MutableCollection, RangeReplaceableCollection, Hashable, ExpressibleByArrayLiteral, CustomStringConvertible {
    @usableFromInline var list: [Int32]?
    @usableFromInline var base: Int32 = 0
    @usableFromInline var run: UInt16 = 0

    public init() {}

    public init(_ list: [Int32]) { self.list = list.isEmpty ? nil : list }

    init(run first: Int32, count: Int) {
        base = first
        run = UInt16(count)
    }

    public init<S: Sequence>(_ elements: S) where S.Element == Int32 {
        self.init(Array(elements))
    }

    public init(arrayLiteral elements: Int32...) {
        self.init(elements)
    }

    public typealias Index = Int
    public typealias Indices = Range<Int>

    @inline(__always)
    public var startIndex: Int { 0 }

    @inline(__always)
    public var endIndex: Int { count }

    @inlinable public var count: Int { list?.count ?? Int(run) }

    @inline(__always)
    public var isEmpty: Bool { count == 0 }

    @inline(__always)
    public func index(after i: Int) -> Int { i + 1 }

    @inline(__always)
    public func index(before i: Int) -> Int { i - 1 }

    public subscript(position: Int) -> Int32 {
        @inline(__always) get {
            if let list { return list[position] }
            precondition(position >= 0 && position < Int(run), "Index out of range")
            return base + Int32(position)
        }
        set {
            materialize()
            list![position] = newValue
        }
    }

    public var array: [Int32] {
        list ?? (0..<Int(run)).map { base + Int32($0) }
    }

    private mutating func materialize() {
        guard list == nil else { return }
        list = array
        base = 0
        run = 0
    }

    public mutating func append(_ newElement: Int32) {
        materialize()
        list!.append(newElement)
    }

    public mutating func replaceSubrange<C: Collection>(_ subrange: Range<Int>, with newElements: C) where C.Element == Int32 {
        materialize()
        list!.replaceSubrange(subrange, with: newElements)
    }

    public mutating func reserveCapacity(_ n: Int) {}

    public static func == (a: NodeChildren, b: NodeChildren) -> Bool {
        if a.list == nil && b.list == nil { return a.run == b.run && (a.run == 0 || a.base == b.base) }
        return a.elementsEqual(b)
    }

    public func hash(into h: inout Hasher) {
        h.combine(count)
        for c in self { h.combine(c) }
    }

    public var description: String { array.description }
}

public struct Node: Hashable {
    public var props: [Prop]
    public var children: NodeChildren
    public var kind: NodeKind
    public var locals: UInt8
    public init(kind: NodeKind, props: [Prop] = [], children: [Int32] = [], locals: UInt8 = 0) {
        self.kind = kind
        self.props = props
        self.children = NodeChildren(children)
        self.locals = locals
    }

    public init(kind: NodeKind, props: [Prop] = [], children: NodeChildren, locals: UInt8 = 0) {
        self.kind = kind
        self.props = props
        self.children = children
        self.locals = locals
    }

    public func prop(_ key: PropKey) -> PropValue? {
        for p in props where p.key == key { return p.value }
        return nil
    }
}

public struct StateSlot: Hashable {
    public var name: String
    public var initial: Value
    public init(name: String, initial: Value) { self.name = name; self.initial = initial }
}

public struct LoomAwaitBranch: Hashable {
    public let function: Int32
    public let args: [Int32]

    public init(function: Int32, args: [Int32]) {
        self.function = function
        self.args = args
    }
}

public enum ActionOp: Hashable {
    case set(slot: Int32, expr: Int32)
    case append(slot: Int32, expr: Int32)
    case remove(slot: Int32, index: Int32)
    case toggle(slot: Int32)
    case emit(name: String, args: [Int32])
    case setField(slot: Int32, index: Int32, field: String, expr: Int32)
    case animate(duration: Int32, ops: [ActionOp])
    case timer(kind: LoomTimerKind, key: Int32?, delay: Int32, target: LoomTimerTarget, ops: [ActionOp])
    case cancelTimer(expr: Int32)
    case ifElse(cond: Int32, then: [ActionOp], otherwise: [ActionOp])
    case host(function: Int32, args: [Int32])
    case bind(expr: Int32)
    case setLocal(index: Int32, expr: Int32)
    case setIndex(slot: Int32, index: Int32, expr: Int32)
    indirect case awaitHost(function: Int32, args: [Int32], timeout: Int32, resultLocal: Int32, resume: Int32, catchLocal: Int32, onError: Int32)
    case awaitGroup(race: Bool, branches: [LoomAwaitBranch], timeout: Int32, resultLocal: Int32, resume: Int32, catchLocal: Int32, onError: Int32)
    case jump(action: Int32)

    @inline(__always) var wireTag: UInt8 {
        switch self {
        case .set: return 0
        case .append: return 1
        case .remove: return 2
        case .toggle: return 3
        case .emit: return 4
        case .setField: return 5
        case .animate: return 6
        case .ifElse: return 7
        case .host: return 8
        case .bind: return 9
        case .setLocal: return 10
        case .setIndex: return 11
        case .timer: return 12
        case .cancelTimer: return 13
        case .awaitHost: return 14
        case .jump: return 15
        case .awaitGroup: return 16
        }
    }

    package var writtenSlot: Int32? {
        switch self {
        case let .set(slot, _), let .append(slot, _), let .remove(slot, _), let .toggle(slot), let .setField(slot, _, _, _), let .setIndex(slot, _, _): return slot
        default: return nil
        }
    }

    package func visit(_ body: (ActionOp) -> Void) {
        body(self)
        switch self {
        case let .animate(_, ops), let .timer(_, _, _, _, ops): for op in ops { op.visit(body) }
        case let .ifElse(_, left, right):
            for op in left { op.visit(body) }
            for op in right { op.visit(body) }
        default: break
        }
    }
}

public struct Handler: Hashable {
    public var name: String
    public var parameters: Int
    public var action: Int32
    func arguments(_ values: [Value]) -> [Value] {
        let count = max(0, parameters)
        if values.count == count { return values }
        if values.count > count { return Array(values.prefix(count)) }
        return values + repeatElement(.null, count: count - values.count)
    }
    public init(name: String, parameters: Int, action: Int32) {
        self.name = name
        self.parameters = parameters
        self.action = action
    }
}

public struct Source: Hashable {
    public var slot: Int32
    public var function: Int32
    public var args: [Int32]
    public init(slot: Int32, function: Int32, args: [Int32]) {
        self.slot = slot
        self.function = function
        self.args = args
    }
}

public struct Action: Hashable {
    public var ops: [ActionOp] { didSet { wireTags = Action.tags(ops) } }
    public var exclusive: Bool
    private(set) var wireTags: UInt32
    public var isAsync: Bool { exclusive || wireTags & ((1 << 14) | (1 << 15) | (1 << 16)) != 0 }

    public init(ops: [ActionOp], exclusive: Bool = false) {
        self.init(ops: ops, tags: Action.tags(ops))
        self.exclusive = exclusive
    }

    init(ops: [ActionOp], tags: UInt32) {
        self.ops = ops
        self.exclusive = false
        self.wireTags = tags
    }

    private static func tags(_ ops: [ActionOp]) -> UInt32 {
        var mask: UInt32 = 0
        for op in ops { op.visit { mask |= 1 << $0.wireTag } }
        return mask
    }
}

struct LoomSlotIndex: Hashable {
    let names: [String: Int]?

    init(_ state: [StateSlot]) {
        guard state.count > 12 else { names = nil; return }
        var d: [String: Int] = [:]
        d.reserveCapacity(state.count)
        for (i, s) in state.enumerated() where d[s.name] == nil { d[s.name] = i }
        names = d
    }

    static func == (a: LoomSlotIndex, b: LoomSlotIndex) -> Bool { true }
    func hash(into h: inout Hasher) {}
}

final class LoomDocumentFacts {
    private let lock = NSLock()
    private var memos: [String: Any] = [:]

    func memo<T>(_ key: String, _ make: () -> T) -> T {
        lock.lock()
        if let stored = memos[key], let known = stored as? T {
            lock.unlock()
            return known
        }
        lock.unlock()
        let made = make()
        lock.lock()
        memos[key] = made
        lock.unlock()
        return made
    }
}

/// What a page uses that older engines of add-ons don't have, and the first version that has it.
public struct LoomEngineFeature: Hashable, Sendable {
    public let version: String
    public let name: String
}

final class LoomNodeFacts {
    let flags: [UInt32]
    let secrets: Set<Int>
    var uses: [(Int, UInt8)]? = nil
    var kinds: UInt64 = 0
    var properties: [UInt32] = []
    var features: [LoomEngineFeature] = []
    var readsImageSizes = false
    var expressions = 0, actions = 0
    var exclusive: [Int] = []
    var opening: [(String, Int)] = []
    var plan: Int?
    var program: [UInt8] = []

    init(flags: [UInt32], secrets: Set<Int>) { (self.flags, self.secrets) = (flags, secrets) }
}

struct LoomPageNames {
    var images: [String] = [], screens: [String] = [], ids: [String] = [], roles: [String] = []
    var events: [(String, Int)] = []
    var calls: [(function: Int, text: String?)] = [], sourceCalls: [(function: Int, text: String?)] = []
    var fields: [String] = [], soleEvents: [String?] = []
}

struct LoomNodeFactsBox: Hashable {
    var facts: LoomNodeFacts?
    static func == (a: LoomNodeFactsBox, b: LoomNodeFactsBox) -> Bool { true }
    func hash(into h: inout Hasher) {}
}

struct LoomDocumentFactsBox: Hashable {
    let facts = LoomDocumentFacts()
    var bundledBytes: [UInt8]?
    static func == (a: LoomDocumentFactsBox, b: LoomDocumentFactsBox) -> Bool { true }
    func hash(into h: inout Hasher) {}
}

package enum LoomSwiftTrial {
    package static let rustOnly = true
    #if DEBUG
    package static var enabled = rustOnly
    #else
    package static let enabled = rustOnly
    #endif
    private static let lock = NSLock()
    package static func write(_ kind: String, _ page: String, _ caller: String, _ reason: String) -> String? {
        let line = [kind, page, caller, reason].map { $0.replacingOccurrences(of: "\n", with: " ").replacingOccurrences(of: "\r", with: " ").replacingOccurrences(of: "\t", with: " ") }.joined(separator: "\t") + "\n"
        guard let path = ProcessInfo.processInfo.environment["TG_RUST_UI_LOG"] else { NSLog("[rust-ui] %@", line); return nil }
        lock.lock(); defer { lock.unlock() }
        if !FileManager.default.fileExists(atPath: path) { FileManager.default.createFile(atPath: path, contents: nil) }
        guard let file = FileHandle(forWritingAtPath: path) else { return nil }
        file.seekToEndOfFile(); file.write(Data(line.utf8)); file.closeFile()
        return path
    }
}

public struct Document: Hashable {
    public static let magic: [UInt8] = Array("LOOM".utf8)
    public static let formatVersion: UInt16 = 10

    public var title: String { didSet { facts = LoomDocumentFactsBox() } }
    public var state: [StateSlot] { didSet { slotIndex = LoomSlotIndex(state); decoded = LoomNodeFactsBox(); facts = LoomDocumentFactsBox() } }
    private var slotIndex: LoomSlotIndex
    public var exprs: [Expr] { didSet { decoded = LoomNodeFactsBox(); facts = LoomDocumentFactsBox() } }
    public var actions: [Action] {
        didSet { hasAsyncActions = actions.contains(where: \.isAsync); decoded = LoomNodeFactsBox(); facts = LoomDocumentFactsBox() }
    }
    private(set) var hasAsyncActions: Bool
    public var nodes: [Node] { didSet { decoded = LoomNodeFactsBox(); facts = LoomDocumentFactsBox() } }
    public var root: Int32 { didSet { decoded = LoomNodeFactsBox(); facts = LoomDocumentFactsBox() } }
    private var facts: LoomDocumentFactsBox
    private var decoded: LoomNodeFactsBox
    public var functions: [String] { didSet { decoded = LoomNodeFactsBox(); facts = LoomDocumentFactsBox() } }
    public var handlers: [Handler] { didSet { decoded = LoomNodeFactsBox(); facts = LoomDocumentFactsBox() } }
    public var sources: [Source] { didSet { decoded = LoomNodeFactsBox(); facts = LoomDocumentFactsBox() } }
    public var meta: LoomRecord { didSet { facts = LoomDocumentFactsBox() } }
    public var vectors: [LoomVector] { didSet { facts = LoomDocumentFactsBox() } }
    private var symbolSlot = LoomDebugSymbolSlot()
    package var pageID: String {
        get { symbolSlot.pageID ?? rustSignature }
        set { symbolSlot.pageID = newValue }
    }
    package func refused(_ reason: String, _ caller: StaticString, _ id: String) {
        _ = LoomSwiftTrial.write("refused." + reason, pageID, String(describing: caller), id.isEmpty ? "-" : id)
    }
    package var rustSignature: String { "\(nodes.count).\(exprs.count).\(actions.count).\(state.count).\(handlers.count)." + state.prefix(6).map(\.name).joined(separator: ",") }
    public var symbols: LoomDebugSymbols? {
        get { symbolSlot.symbols }
        set { symbolSlot.symbols = newValue }
    }

    public init(title: String = "", state: [StateSlot] = [], exprs: [Expr] = [], actions: [Action] = [], nodes: [Node] = [Node(kind: .spacer)], root: Int32 = 0, functions: [String] = [], handlers: [Handler] = [], sources: [Source] = [], meta: LoomRecord = LoomRecord(), vectors: [LoomVector] = []) {
        self.init(title: title, state: state, linked: exprs, actions: actions, nodes: nodes, root: root, functions: functions, handlers: handlers, sources: sources, meta: meta, vectors: vectors)
    }

    init(title: String, state: [StateSlot], linked exprs: [Expr], actions: [Action], nodes: [Node], root: Int32, functions: [String], handlers: [Handler], sources: [Source], meta: LoomRecord, vectors: [LoomVector], bundledBytes: [UInt8]? = nil, nodeFacts: LoomNodeFacts? = nil) {
        decoded = LoomNodeFactsBox(facts: nodeFacts)
        facts = LoomDocumentFactsBox(bundledBytes: bundledBytes)
        self.vectors = vectors
        self.sources = sources
        self.meta = meta
        self.functions = functions
        self.handlers = handlers
        self.title = title
        self.state = state
        self.slotIndex = LoomSlotIndex(state)
        self.exprs = exprs
        self.actions = actions
        self.hasAsyncActions = actions.contains(where: \.isAsync)
        self.nodes = nodes
        self.root = root
    }

    var bundledBytes: [UInt8]? { facts.bundledBytes }
    package var identityToken: AnyObject { facts.facts }

    public func memoized<T>(_ key: String, _ make: () -> T) -> T { facts.facts.memo(key, make) }

    public func uses(_ keys: PropKey...) -> Bool {
        let set = nodeFacts.properties
        return keys.contains { Int($0.rawValue / 32) < set.count && set[Int($0.rawValue / 32)] & 1 << ($0.rawValue % 32) != 0 }
    }

    func hasNode(_ fact: Int) -> Bool { nodeFacts.flags.contains { $0 & UInt32(fact) != 0 } }
    package var hasStyledText: Bool { hasNode(LOOM_NODE_STYLED_TEXT) }

    /// From the decoder when the document was read from bytes, one word for each node.
    public var nodeCount: Int { decoded.facts?.flags.count ?? nodes.count }

    /// Whether a `node3d` names a model file. A document whose facts can't be read counts as one that does.
    public var usesModelAssets: Bool {
        let flags = nodeFacts.flags
        return flags.count != nodeCount || flags.contains { $0 & UInt32(LOOM_NODE_HOLDS_MODEL) != 0 }
    }

    /// In the order in which an add-on's author is told about them.
    public var engineFeatures: [LoomEngineFeature] { nodeFacts.features }

    public var constantImageNames: [String] { names.images }

    package var screenNames: [String] { names.screens }

    public var actionCount: Int { nodeFacts.actions }

    public var expressionCount: Int { nodeFacts.expressions }

    public var hostCalls: [(function: Int, text: String?)] { names.calls }

    public var sourceCalls: [(function: Int, text: String?)] { names.sourceCalls }

    public var fieldNames: [String] { names.fields }

    public func soleEvent(ofAction action: Int32) -> String? {
        names.soleEvents.indices.contains(Int(action)) ? names.soleEvents[Int(action)] : nil
    }

    public func has(_ kind: NodeKind) -> Bool { nodeFacts.kinds & 1 << kind.rawValue != 0 }

    var nodeFacts: LoomNodeFacts {
        decoded.facts ?? memoized("nodeFacts") {
            (try? Document(data: encoded(), limits: .bundled))?.decoded.facts ?? LoomNodeFacts(flags: [], secrets: nodes.isEmpty ? [] : Set(state.indices))
        }
    }

    package func nodes(flagged fact: Int) -> Set<Int32> {
        Set(nodeFacts.flags.enumerated().lazy.filter { $0.element & UInt32(fact) != 0 }.map { Int32($0.offset) })
    }

    package var tooltipNodes: Set<Int32>? {
        let found = uses(.tooltip) ? memoized("tooltipNodes") { nodes(flagged: LOOM_NODE_HOLDS_TOOLTIP) } : []
        return found.isEmpty ? nil : found
    }

    package var hasAppearanceHandlers: Bool { uses(.onAppear, .onDisappear) }

    package var hasRowPins: Bool { uses(.rowPin) }

    package var hasScrollPaths: Bool { uses(.scrollPath) }

    public var hasFlightTargets: Bool { uses(.flightTarget) }
    package var hasFlights: Bool { uses(.flightSource, .flightTarget) }

    public var usesFractionalFrames: Bool { meta["pixelSnap"] != nil }

    func word(ofNode node: Int32) -> UInt32 {
        let flags = nodeFacts.flags
        return flags.indices.contains(Int(node)) ? flags[Int(node)] : 0
    }

    func node(_ node: Int32, is fact: Int) -> Bool { word(ofNode: node) & UInt32(fact) != 0 }


    public func slot(named name: String) -> Int? {
        if let names = slotIndex.names { return names[name] }
        return state.firstIndex { $0.name == name }
    }

    public var secretSlots: Set<Int> { nodeFacts.secrets }
}

extension Document {
    var functionUses: [(String, LoomFunction.Kind?)]? {
        nodeFacts.uses?.map { (functions[$0.0], LoomFunction.Kind(rawValue: $0.1)) }
    }

}
