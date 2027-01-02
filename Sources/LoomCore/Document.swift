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
}

package struct Prop {
    package enum Value { case binding(Int32), action(Int32) }
    package let key: PropKey
    package let value: Value
}

public struct StateSlot: Hashable {
    public var name: String
    public var initial: Value
    public init(name: String, initial: Value) { self.name = name; self.initial = initial }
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
    var flags: [UInt32] = []
    var secrets: Set<Int> = []
    var uses: [(Int, UInt8)]? = nil
    var kinds: UInt64 = 0
    var properties: [UInt32] = []
    var features: [LoomEngineFeature] = []
    var readsImageSizes = false, waits = false
    var expressions = 0, actions = 0
    var exclusive: [Int] = []
    var opening: [(String, Int)] = []
    var plan: Int?
    var program: [UInt8] = []
}

struct LoomPageNames {
    var images: [String] = [], screens: [String] = [], ids: [String] = [], roles: [String] = []
    var events: [(String, Int)] = []
    var calls: [(function: Int, text: String?)] = [], sourceCalls: [(function: Int, text: String?)] = []
    var fields: [String] = [], soleEvents: [String?] = []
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

    let bytes: [UInt8]
    public var title: String { didSet { if title != oldValue { (facts, isEdited) = (LoomDocumentFacts(), true) } } }
    public let state: [StateSlot]
    let slotIndex: [String: Int]?
    public let root: Int32
    public let functions: [String]
    public let handlers: [Handler]
    public let sources: [Source]
    public var meta: LoomRecord { didSet { if meta != oldValue { (facts, isEdited) = (LoomDocumentFacts(), true) } } }
    private(set) var isEdited = false
    public let vectors: [LoomVector]
    let nodeFacts: LoomNodeFacts
    private var facts = LoomDocumentFacts()
    private var symbolSlot = LoomDebugSymbolSlot()
    package var pageID: String {
        get { symbolSlot.pageID ?? rustSignature }
        set { symbolSlot.pageID = newValue }
    }
    package func refused(_ reason: String, _ caller: StaticString, _ id: String) {
        _ = LoomSwiftTrial.write("refused." + reason, pageID, String(describing: caller), id.isEmpty ? "-" : id)
    }
    package var rustSignature: String { "\(nodeCount).\(expressionCount).\(actionCount).\(state.count).\(handlers.count)." + state.prefix(6).map(\.name).joined(separator: ",") }
    public var symbols: LoomDebugSymbols? {
        get { symbolSlot.symbols }
        set { symbolSlot.symbols = newValue }
    }

    public init(meta: LoomRecord = LoomRecord()) {
        self = Self.blank
        (self.meta, isEdited) = (meta, !meta.isEmpty)
        facts = LoomDocumentFacts()
    }

    private static let blank = try! Document(data: Data(magic + [6, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, NodeKind.spacer.rawValue, 0, 0, 0, 0, 0, 0, 7, 0, 0]))

    public static func == (a: Document, b: Document) -> Bool { a.bytes == b.bytes && a.title == b.title && a.meta == b.meta }

    public func hash(into h: inout Hasher) { h.combine(bytes) }

    package var identityToken: AnyObject { facts }

    public func memoized<T>(_ key: String, _ make: () -> T) -> T { facts.memo(key, make) }

    public func uses(_ keys: PropKey...) -> Bool {
        let set = nodeFacts.properties
        return keys.contains { Int($0.rawValue / 32) < set.count && set[Int($0.rawValue / 32)] & 1 << ($0.rawValue % 32) != 0 }
    }

    func hasNode(_ fact: Int) -> Bool { nodeFacts.flags.contains { $0 & UInt32(fact) != 0 } }
    package var hasStyledText: Bool { hasNode(LOOM_NODE_STYLED_TEXT) }

    public var nodeCount: Int { nodeFacts.flags.count }

    /// Whether a `node3d` names a model file.
    public var usesModelAssets: Bool { hasNode(LOOM_NODE_HOLDS_MODEL) }

    /// In the order in which an add-on's author is told about them.
    public var engineFeatures: [LoomEngineFeature] { nodeFacts.features }

    public var constantImageNames: [String] { names.images }

    package var screenNames: [String] { names.screens }

    public var actionCount: Int { nodeFacts.actions }

    var hasAsyncActions: Bool { nodeFacts.waits }

    public var expressionCount: Int { nodeFacts.expressions }

    public var hostCalls: [(function: Int, text: String?)] { names.calls }

    public var sourceCalls: [(function: Int, text: String?)] { names.sourceCalls }

    public var fieldNames: [String] { names.fields }

    public func soleEvent(ofAction action: Int32) -> String? {
        names.soleEvents.indices.contains(Int(action)) ? names.soleEvents[Int(action)] : nil
    }

    public func has(_ kind: NodeKind) -> Bool { nodeFacts.kinds & 1 << kind.rawValue != 0 }

    package var isBlank: Bool { nodeFacts.kinds == 1 << NodeKind.spacer.rawValue }

    package func nodes(flagged fact: Int) -> Set<Int32> {
        Set(nodeFacts.flags.enumerated().lazy.filter { $0.element & UInt32(fact) != 0 }.map { Int32($0.offset) })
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
        if let slotIndex { return slotIndex[name] }
        return state.firstIndex { $0.name == name }
    }

    public var secretSlots: Set<Int> { nodeFacts.secrets }
}

extension Document {
    var functionUses: [(String, LoomFunction.Kind?)]? {
        nodeFacts.uses?.map { (functions[$0.0], LoomFunction.Kind(rawValue: $0.1)) }
    }

}
