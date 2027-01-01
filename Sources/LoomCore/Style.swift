import CLoomBridge
import LoomBridge
import Foundation
import LoomGeometry

public enum ColorRef: Hashable {
    case token(String)
    case rgba(UInt32)
    indirect case themed(ColorRef, ColorRef)
    indirect case alpha(ColorRef, Double)
    indirect case shade(ColorRef, Double)
    indirect case mix(ColorRef, ColorRef, Double)
    indirect case mixColors(ColorRef, ColorRef, Double)
    indirect case mixHSB(ColorRef, ColorRef, Double)
    indirect case fixed(ColorRef, Double)

    public static let maxLength = 64
    public static let maxMixedLength = 160
    public static let shadeAmount = 0.15

    public init?(_ v: Value) {
        guard case let .string(s) = v else { return nil }
        self.init(string: s)
    }

    public init?(string s: String) {
        guard let color = Self.parse(s, 0) else { return nil }
        self = color
    }

    public static func hexRGBA(_ text: String) -> UInt32? {
        guard case let .rgba(value) = parse(text, 2) else { return nil }
        return value
    }

    public static func operand(_ v: Value) -> ColorRef? {
        guard case let .string(text) = v else { return nil }
        return parse(text, 1)
    }

    private static let lock = NSLock()
    private static var colors = [(String, ColorRef)](repeating: ("", .rgba(0)), count: 12 * (maxMixedLength + 1))

    @inline(__always) private static func parse(_ text: String, _ mode: Int) -> ColorRef? {
        let size = text.utf8.count
        guard size > 0, size <= maxMixedLength else { return nil }
        let index = (3 * size + mode) * 4
        lock.lock()
        for i in index..<(index + 4) where colors[i].0 == text {
            let hit = colors[i].1
            lock.unlock()
            return hit
        }
        lock.unlock()
        guard let value = transform(["color", "operand", "hex"][mode], .string(text)) else { return nil }
        if text.utf8.allSatisfy({ $0 < 128 }) {
            lock.withLock {
                for i in (index + 1...index + 3).reversed() { colors[i] = colors[i - 1] }
                colors[index] = (text, value)
            }
        }
        return value
    }

    private static func read(_ r: inout LoomRustReader, _ depth: Int = 0) -> ColorRef? {
        guard depth < 64, let tag = r.byte() else { return nil }
        switch tag {
        case 0: return r.text().map(ColorRef.token)
        case 1: return r.count().map { .rgba(UInt32($0)) }
        case 2:
            guard let a = read(&r, depth + 1), let b = read(&r, depth + 1) else { return nil }
            return .themed(a, b)
        case 3...8:
            guard let n = r.double(), let a = read(&r, depth + 1) else { return nil }
            if tag == 3 { return .shade(a, n) }
            if tag == 4 { return .alpha(a, n) }
            if tag == 5 { return .fixed(a, n) }
            guard let b = read(&r, depth + 1) else { return nil }
            return tag == 6 ? .mix(a, b, n) : tag == 7 ? .mixColors(a, b, n) : .mixHSB(a, b, n)
        default: return nil
        }
    }

    private var packet: Value {
        switch self {
        case let .token(t): return .string(t)
        case let .rgba(v): return .int(Int(v))
        case let .themed(a, b): return .list([a.packet, b.packet])
        case let .shade(a, n): return .list(["shade", a.packet, .double(n)])
        case let .alpha(a, n): return .list(["alpha", a.packet, .double(n)])
        case let .fixed(a, n): return .list(["fixed", a.packet, .double(n)])
        case let .mix(a, b, n): return .list(["mix", a.packet, b.packet, .double(n)])
        case let .mixColors(a, b, n): return .list(["rgb", a.packet, b.packet, .double(n)])
        case let .mixHSB(a, b, n): return .list(["hsb", a.packet, b.packet, .double(n)])
        }
    }

    private static func answer(_ args: [Value]) -> [UInt8]? {
        let bytes = LoomRustPacket(.list(args)).bytes
        return try? loom_color_transform(0, bytes, bytes.count).bytes()
    }

    private static func transform(_ args: Value...) -> ColorRef? {
        guard let bytes = answer(args) else { return nil }
        var reader = LoomRustReader(bytes)
        guard let color = read(&reader), reader.isAtEnd else { return nil }
        return color
    }

    public static func shaded(_ c: ColorRef, _ factor: Double) -> ColorRef? { transform("shade", c.packet, .double(factor)) }
    public static func mixed(_ a: ColorRef, _ b: ColorRef, _ amount: Double) -> ColorRef? { transform("mix", a.packet, b.packet, .double(amount)) }
    public static func withAlpha(_ c: ColorRef, _ alpha: Double) -> ColorRef? { transform("fixed", c.packet, .double(alpha)) }
    public static func mixedGenericRGB(_ from: ColorRef, _ to: ColorRef, _ fraction: Double, hsb: Bool = false) -> ColorRef { transform(hsb ? "hsb" : "rgb", from.packet, to.packet, .double(fraction)) ?? from }
    public static func hsl(_ h: Double, _ s: Double, _ l: Double, _ a: Double = 1) -> UInt32 {
        guard case let .rgba(value) = transform("hsl", .double(h), .double(s), .double(l), .double(a)) else { return 0 }
        return value
    }

    public var string: String {
        if case let .token(token) = self { return token }
        if case let .rgba(value) = self {
            let hex = String(value, radix: 16)
            return "#" + String(repeating: "0", count: 8 - hex.count) + hex
        }
        return String(decoding: Self.answer([packet]) ?? [], as: UTF8.self)
    }

    public static func mixedComponents(_ a: SIMD4<Double>, _ b: SIMD4<Double>, _ t: Double) -> SIMD4<Double> {
        let alpha = a.w + (b.w - a.w) * t
        guard alpha > 0 else { return .zero }
        let from = a * a.w
        var mixed = (from + (b * b.w - from) * t) / alpha
        mixed.w = alpha
        return mixed
    }

    public static func scaledBrightness(_ c: SIMD4<Double>, _ k: Double) -> SIMD4<Double> {
        let value = Swift.max(c.x, c.y, c.z)
        guard value > 0 else { return c }
        var scaled = c * (Swift.min(1, value * k) / value)
        scaled.w = c.w
        return scaled
    }

    public static func components(_ v: UInt32) -> SIMD4<Double> {
        SIMD4(Double(v >> 24), Double(v >> 16 & 0xff), Double(v >> 8 & 0xff), Double(v & 0xff)) / 255
    }

    @inlinable public static func packed(_ c: SIMD4<Double>) -> UInt32 {
        let b = (pointwiseMax(.zero, pointwiseMin(.one, c)) * 255.0).rounded(.toNearestOrAwayFromZero)
        return UInt32(b.x) << 24 | UInt32(b.y) << 16 | UInt32(b.z) << 8 | UInt32(b.w)
    }
}

public enum Align: UInt8 {
    case start, center, end, stretch

    func rtl(_ natural: Bool) -> Align { natural ? self : self == .start ? .end : self == .end ? .start : self }
}

public enum LoomFontFeatures {
    private static let lock = NSLock()
    private static var names = [""], ids: [String: UInt16] = [:]

    public static func set(of v: Value) -> UInt16 {
        var tags: [Substring] = []
        let add: (Substring) -> Void = { tag in
            if tag.utf8.count == 4, tag.utf8.allSatisfy({ ($0 >= 48 && $0 <= 57) || ($0 >= 65 && $0 <= 90) || ($0 >= 97 && $0 <= 122) }), !tags.contains(tag) { tags.append(tag) }
        }
        let trim: (Unicode.Scalar) -> Bool = { $0 == "\t" || $0 == " " || $0 == "\u{a0}" || $0 == "\u{1680}" || ($0 >= "\u{2000}" && $0 <= "\u{200b}") || $0 == "\u{202f}" || $0 == "\u{205f}" || $0 == "\u{3000}" }
        switch v {
        case let .string(s):
            for var part in s.unicodeScalars.split(whereSeparator: { $0 == "," }) {
                while let f = part.first, trim(f) { part = part.dropFirst() }
                while let l = part.last, trim(l) { part = part.dropLast() }
                add(Substring(part))
            }
        case let .list(items): for item in items { if case let .string(s) = item { add(s[...]) } }
        default: return 0
        }
        guard !tags.isEmpty else { return 0 }
        let name = tags.joined(separator: ",")
        lock.lock(); defer { lock.unlock() }
        if let id = ids[name] { return id }
        guard names.count < 1024 else { return 0 }
        let id = UInt16(names.count)
        names.append(name); ids[name] = id
        return id
    }

    public static func tags(of set: UInt16) -> String? {
        guard set != 0 else { return nil }
        lock.lock(); defer { lock.unlock() }
        return Int(set) < names.count ? names[Int(set)] : nil
    }
}

public struct FontSpec: Hashable {
    public var style: String? = nil
    public var size: CGFloat? = nil
    public var familyIndex: UInt8 = 0
    public var featureSet: UInt16 = 0
    public var weight: String? = nil
    public var monospaced: Bool? = nil
    public var digits: Bool? = nil
    public var lineHeightBits: UInt16 = 0
    public var design: UInt8 = 0

    public var family: String? {
        get { LoomFontFamilies.name(of: familyIndex) }
        set { familyIndex = newValue.map { LoomFontFamilies.index(of: $0) } ?? 0 }
    }

    @inlinable public init(style: String? = nil, size: CGFloat? = nil, weight: String? = nil, monospaced: Bool? = nil, digits: Bool? = nil, lineHeightBits: UInt16 = 0, design: UInt8 = 0, features: String? = nil) {
        (self.style, self.size, self.weight, self.monospaced, self.digits, self.lineHeightBits, self.design) = (style, size, weight, monospaced, digits, lineHeightBits, design)
        self.featureSet = features.map { LoomFontFeatures.set(of: .string($0)) } ?? 0
    }

    @inlinable public func merged(with parent: FontSpec) -> FontSpec {
        var merged = FontSpec(style: style ?? parent.style, size: style == nil ? size ?? parent.size : size,
            weight: style == nil ? weight ?? parent.weight : weight, monospaced: monospaced ?? parent.monospaced,
            digits: monospaced == nil ? digits ?? parent.digits : digits, lineHeightBits: lineHeightBits == 0 ? parent.lineHeightBits : lineHeightBits,
            design: design == 0 ? parent.design : design)
        merged.featureSet = featureSet == 0 ? parent.featureSet : featureSet
        merged.familyIndex = monospaced != true && familyIndex == 0 ? parent.familyIndex : familyIndex
        return merged
    }

    public var features: String? { LoomFontFeatures.tags(of: featureSet) }

    public static func designCode(_ v: Value) -> UInt8 {
        v.asString.map { $0 == "default" ? 1 : $0 == "rounded" ? 2 : $0 == "serif" ? 3 : $0 == "monospaced" || $0 == "mono" ? 4 : $0 == "app" ? 5 : 0 } ?? 0
    }

    public var designName: String? {
        switch design {
        case 2: "rounded"
        case 3: "serif"
        case 4: "monospaced"
        case 5: "app"
        default: nil
        }
    }

    static func encodeLineHeight(_ value: Double, points: Bool, positive: Bool) -> UInt16 {
        if positive && (!value.isFinite || value <= 0) { return 0 }
        return UInt16(Double.maximum(1, Double.minimum(32767, (value * (points ? 16 : 1000)).rounded()))) | (points ? 0x8000 : 0)
    }

    private func readHeight(points: Bool) -> CGFloat? {
        lineHeightBits == 0 || (lineHeightBits & 0x8000 != 0) != points ? nil : CGFloat(lineHeightBits & 0x7fff) / (points ? 16 : 1000)
    }

    public var lineHeightMultiple: CGFloat? {
        get { readHeight(points: false) }
        set { lineHeightBits = newValue.map { FontSpec.encodeLineHeight($0, points: false, positive: false) } ?? 0 }
    }

    public var lineHeightPoints: CGFloat? {
        get { readHeight(points: true) }
        set { lineHeightBits = newValue.map { FontSpec.encodeLineHeight($0, points: true, positive: false) } ?? 0 }
    }

    public func lineHeight(pointSize: CGFloat) -> CGFloat? {
        if let m = lineHeightMultiple { return pointSize * m }
        return lineHeightPoints
    }
}

public struct Insets: Hashable {
    public var top: CGFloat = 0, leading: CGFloat = 0, bottom: CGFloat = 0, trailing: CGFloat = 0
    public init(top: CGFloat = 0, leading: CGFloat = 0, bottom: CGFloat = 0, trailing: CGFloat = 0) {
        (self.top, self.leading, self.bottom, self.trailing) = (top, leading, bottom, trailing)
    }
    public var horizontal: CGFloat { leading + trailing }
    public var vertical: CGFloat { top + bottom }
}

protocol StylePart: Hashable {
    static var defaults: Self { get }
}

final class StyleBox<Part: StylePart>: Hashable {
    var v: Part
    init(_ v: Part) { self.v = v }
    static func == (a: StyleBox, b: StyleBox) -> Bool { a === b || a.v == b.v }
    func hash(into h: inout Hasher) { h.combine(v) }
}

private func uniqueBox<Part: StylePart>(_ box: inout StyleBox<Part>?) -> StyleBox<Part> {
    if isKnownUniquelyReferenced(&box), let box { return box }
    let fresh = StyleBox(box?.v ?? Part.defaults)
    box = fresh
    return fresh
}

struct Rare: StylePart {
    var tint: ColorRef? = nil
    var borderColor: ColorRef? = nil
    var borderWidth: CGFloat = 0
    var shadow: CGFloat = 0
    var animation: Double = 0
    var offsetX: CGFloat = 0
    var offsetY: CGFloat = 0
    var scale: CGFloat = 1
    var scaleX: CGFloat = 1
    var scaleY: CGFloat = 1
    var rotation: CGFloat = 0
    var id: String = ""
    var layoutDirection: UInt8 = 0
    var flipsForRightToLeft: Bool = false
    var aboveNatives: Bool = false
    var scrollIndicators: Bool = true
    var yieldsToControls: Bool = false
    var declinesFocus: Bool = false
    var dragThreshold: CGFloat? = nil
    var longPressDelay: Double? = nil
    var onAppear: Int32? = nil
    var onDisappear: Int32? = nil
    var flightTarget: Value = .null
    var rowPin: Value = .null
    var scrollPath: Value = .null
    var embedState: Value = .null
    var symbol: Value = .null
    var skipsTab: Bool = false
    var busy: Bool = false
    var hitThrough: Bool = false
    var roundHit: Bool = false
    var holdsFirst: Bool = false
    var linearGray: Bool = false
    var originalColors: Bool = false
    var greyTint: Bool = false
    var windowPointerPress: Bool = false
    var caretColor: ColorRef? = nil
    var morphRadius: Value = .null
    var stripWheel: Bool = false
    var stripPassesWheel: Bool = false
    var blocksPaging: Bool = false
    var swallowsScroll: Bool = false
    var controlled: Bool = false
    var hardEdges: Bool = false
    var hold: Bool = false
    var fx: StyleBox<RareFx>? = nil
    var text: StyleBox<RareText>? = nil
    var control: StyleBox<RareControl>? = nil
    var access: StyleBox<RareAccess>? = nil
    var motion: StyleBox<RareMotion>? = nil
    var interact: StyleBox<RareInteract>? = nil
    var layout: StyleBox<RareLayout>? = nil
    static let defaults = Rare()
}

struct RareFx: StylePart {
    var contentTransition: String = ""
    var textTransitionFlags: UInt8 = 0
    var flags: UInt16 = 0
    var gradient: Value = .null
    var shadowStyle: Value = .null
    var blur: CGFloat = 0
    var rotation3D: Value = .null
    var mask: Value = .null
    var pathData: String = ""
    var particles: Value = .null
    var transform: Value = .null
    var anchor: Value = .null
    var blend: String = ""
    var backdrop: Value = .null
    var stroke: Value = .null
    var dash: Value = .null
    var lineCap: String = ""
    var lineJoin: String = ""
    var fillRule: String = ""
    var maskContent: Bool = false
    var preventsCapture: Bool = false
    var cube: Value = .null
    var shader: Value = .null
    var physics: Value = .null
    var body: Value = .null
    var joint: Value = .null
    var scene3d: Value = .null
    var node3d: Value = .null
    var panel3d: Value = .null
    var sound: Value = .null
    var audio: Value = .null
    static let defaults = RareFx()
}

struct RareText: StylePart {
    var placeholder: String = ""
    var markdown: String = ""
    var markdownInk: ColorRef? = nil
    var markdownLink: String = ""
    var markdownLinkInk: ColorRef? = nil
    var placeholderLines: Int = 1
    var strikethrough: Bool = false
    var underline: Bool = false
    var legacyStrike: Bool = false
    var selectable: Bool = false
    var selectWhole: Bool = false
    var secure: Bool = false
    var limit: Int = 0
    var secretField: String = ""
    var secretText: String = ""
    var secretFormat: String = ""
    var allow: String = ""
    var prefix: String = ""
    var suffix: String = ""
    var contentType: String = ""
    var overlapping: Bool = false
    var fit: Bool = false
    var glassSize: String = ""
    var spans: Value = .null
    var contentMode: String = ""
    var crossfade: Double = 0
    var crossfadesHosted: Bool = false
    var counter: String = ""
    var roll: Value = .null
    var alongPath: Value = .null
    var truncation: UInt8 = 0
    var firstLineIndent: CGFloat = 0
    var kerning: CGFloat = 0
    var glyphRange: Value = .null
    var smoothFonts: Bool = false
    var rich: Value = .null
    static let defaults = RareText()
}

struct RareControl: StylePart {
    var minValue: Double = 0
    var maxValue: Double = 1
    var columns: Int = 2
    var onChange: Int32? = nil
    var onDrag: Int32? = nil
    var onMove: Int32? = nil
    var steps: Value = .null
    var markers: Value = .null
    var pager: Bool = false
    var elastic: LoomElastic? = nil
    var lineWidth: CGFloat? = nil
    var vertical: Bool = false
    var reveal: Value = .null
    var scrollBinding: Int32? = nil
    var geometryBinding: Int32? = nil
    var menuPoint: Bool = false
    var tapPoint: Bool = false
    var hoverPoint: Bool = false
    var onReveal: Int32? = nil
    var checkmark: String = ""
    var offTint: ColorRef? = nil
    var disabledTint: ColorRef? = nil
    var glassGroup: CGFloat = -1
    var linear: Value = .null
    var playback: Value = .null
    var knob: CGFloat? = nil
    var chart: StyleBox<RareChart>?
    static let defaults = RareControl()
}

struct RareChart: StylePart {
    var chartType: String = "line"
    var chartOptions: Value = .null
    static let defaults = RareChart()
}

struct RareAccess: StylePart {
    var accessibilityLabel: String = ""
    var accessibilityRole: String = ""
    var accessibilityValue: Value = .null
    var accessibilityHelp: String = ""
    var accessibilitySelected: Bool? = nil
    var accessibilityAction: String = ""
    var onAccessibilityPress: Int32? = nil
    var accessibilityUnclippedFrame = false
    static let defaults = RareAccess()
}

struct RareMotion: StylePart {
    var animationCurve: LoomCurve? = nil
    var keyframes: LoomKeyframes? = nil
    var layerFlags: UInt8 = 0
    var transition: String = ""
    var hostedMotion: StyleBox<LoomNativeMotion>? = nil
    var zIndex: Double = 0
    static let defaults = RareMotion()
}

struct RareInteract: StylePart {
    var onMenu: Int32? = nil
    var onLink: Int32? = nil
    var pressColor: ColorRef? = nil
    var tapOnPress: Bool = false
    var moveDisabled: Bool = false
    var pressScale: CGFloat = 1
    var hoverColor: ColorRef? = nil
    var ripple: ColorRef? = nil
    var pressOpacity: CGFloat = 0.6
    var onLongPress: Int32? = nil
    var onSwipe: Int32? = nil
    var onHover: Int32? = nil
    var onRemove: Int32? = nil
    var onScrub: Int32? = nil
    var onPage: Int32? = nil
    var hoverImage: String = ""
    var pressImage: String = ""
    var hoverTint: ColorRef? = nil
    var pressTint: ColorRef? = nil
    var cursor: String = ""
    var tooltip: String = ""
    var onDrop: Int32? = nil
    var onDropHover: Int32? = nil
    var onFocus: Int32? = nil
    var dropKinds: UInt8 = DropKinds.all
    var onDoubleTap: Int32? = nil
    var onTextAction: Int32? = nil
    var onMagnify: Int32? = nil
    var onRotate: Int32? = nil
    var onPress: Int32? = nil
    var onScroll: Int32? = nil
    var onLook: Int32? = nil
    static let defaults = RareInteract()
}

struct RareLayout: StylePart {
    var aspect: CGFloat? = nil
    var minHeight: CGFloat? = nil
    var corners: Value = .null
    var borderSides: Value = .null
    var alignSelf: Value = .null
    var contentInsets: Value = .null
    var scrollerInsets: Value = .null
    static let defaults = RareLayout(aspect: nil)
}

@dynamicMemberLookup public struct Style: Hashable {
    var rare: StyleBox<Rare>? = nil

    private mutating func ownRare() -> StyleBox<Rare> { uniqueBox(&rare) }
    @inline(__always)
    private mutating func own<Part: StylePart>(_ part: WritableKeyPath<Rare, StyleBox<Part>?>) -> StyleBox<Part> {
        let rare = ownRare()
        var box: StyleBox<Part>?
        swap(&box, &rare.v[keyPath: part])
        let own = uniqueBox(&box)
        rare.v[keyPath: part] = own
        return own
    }
    private mutating func ownChart() -> StyleBox<RareChart> {
        let control = own(\.control)
        var chart: StyleBox<RareChart>?
        swap(&chart, &control.v.chart)
        let own = uniqueBox(&chart)
        control.v.chart = own
        return own
    }

    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<Rare, T>) -> T {
        @inline(__always) get { rare?.v[keyPath: part] ?? Rare.defaults[keyPath: part] }
        @inline(__always) set { if rare != nil || newValue != Rare.defaults[keyPath: part] { ownRare().v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareFx, T>) -> T {
        @inline(__always) get { rare?.v.fx?.v[keyPath: part] ?? RareFx.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.fx != nil || newValue != RareFx.defaults[keyPath: part] { own(\.fx).v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareText, T>) -> T {
        @inline(__always) get { rare?.v.text?.v[keyPath: part] ?? RareText.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.text != nil || newValue != RareText.defaults[keyPath: part] { own(\.text).v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareControl, T>) -> T {
        @inline(__always) get { rare?.v.control?.v[keyPath: part] ?? RareControl.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.control != nil || newValue != RareControl.defaults[keyPath: part] { own(\.control).v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareAccess, T>) -> T {
        @inline(__always) get { rare?.v.access?.v[keyPath: part] ?? RareAccess.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.access != nil || newValue != RareAccess.defaults[keyPath: part] { own(\.access).v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareMotion, T>) -> T {
        @inline(__always) get { rare?.v.motion?.v[keyPath: part] ?? RareMotion.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.motion != nil || newValue != RareMotion.defaults[keyPath: part] { own(\.motion).v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareInteract, T>) -> T {
        @inline(__always) get { rare?.v.interact?.v[keyPath: part] ?? RareInteract.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.interact != nil || newValue != RareInteract.defaults[keyPath: part] { own(\.interact).v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareLayout, T>) -> T {
        @inline(__always) get { rare?.v.layout?.v[keyPath: part] ?? RareLayout.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.layout != nil || newValue != RareLayout.defaults[keyPath: part] { own(\.layout).v[keyPath: part] = newValue } }
    }
    subscript<T: Equatable>(dynamicMember part: WritableKeyPath<RareChart, T>) -> T {
        @inline(__always) get { rare?.v.control?.v.chart?.v[keyPath: part] ?? RareChart.defaults[keyPath: part] }
        @inline(__always) set { if rare?.v.control?.v.chart != nil || newValue != RareChart.defaults[keyPath: part] { ownChart().v[keyPath: part] = newValue } }
    }

    package var isPlainLeaf: Bool {
        if hidden { return false }
        guard let b = rare else { return true }
        if let f = b.v.fx, f.v.mask != .null || hasNonShapeEffects { return false }
        if let c = b.v.control, c.v.glassGroup >= 0 || c.v.reveal != .null { return false }
        if let k = b.v.motion?.v.keyframes, !k.onlyMovesLayer { return false }
        if let i = b.v.interact, i.v.hoverColor != nil || i.v.pressColor != nil || i.v.ripple != nil || !i.v.hoverImage.isEmpty || !i.v.pressImage.isEmpty || i.v.hoverTint != nil || i.v.pressTint != nil { return false }
        return true
    }
    package var pageTextFlow: (align: Align, indentsFromRight: Bool) {
        guard rare?.v.layoutDirection == Style.rightToLeftDirection else { return (textAlign, false) }
        return (textAlign.rtl(naturalTextAlignment), (rare?.v.text?.v.firstLineIndent ?? 0) > 0 && !naturalTextAlignment)
    }
    package var isDirectText: Bool {
        guard isPlainLeaf else { return false }
        guard let t = rare?.v.text else { return true }
        return t.v.counter.isEmpty && t.v.roll == .null && t.v.alongPath == .null
    }
    package var hasCounter: Bool { !(rare?.v.text?.v.counter.isEmpty ?? true) }
    package var isPrivateInput: Bool { rare?.v.text.map { $0.v.secure || !$0.v.secretField.isEmpty } ?? false }
    package var followsPath: Bool { rare?.v.text.map { $0.v.alongPath != .null } ?? false }
    package var textPath: LoomTextPathSpec? { rare?.v.text.flatMap { LoomTextPathSpec($0.v.alongPath) } }
    package var leafText: (spans: Value, strike: Bool, underline: Bool, legacyStrike: Bool, smooth: Bool, firstLineIndent: CGFloat, secretText: String, secretFormat: String, markdownLinkInk: ColorRef?, markdown: String, markdownInk: ColorRef?, markdownLink: String, truncation: UInt8, kerning: CGFloat)? {
        rare?.v.text.map { ($0.v.spans, $0.v.strikethrough, $0.v.underline, $0.v.legacyStrike, $0.v.smoothFonts, $0.v.firstLineIndent, $0.v.secretText, $0.v.secretFormat, $0.v.markdownLinkInk, $0.v.markdown, $0.v.markdownInk, $0.v.markdownLink, $0.v.truncation, $0.v.kerning) }
    }
    package var leafImage: (mode: String, symbol: Value, checkmark: String, linearGray: Bool, originalColors: Bool, greyTint: Bool) {
        guard let b = rare else { return ("", .null, "", false, false, false) }
        return (b.v.text?.v.contentMode ?? "", b.v.symbol, b.v.control?.v.checkmark ?? "", b.v.linearGray, b.v.originalColors, b.v.greyTint)
    }

    public var tint: ColorRef? { get { self[dynamicMember: \Rare.tint] } set { self[dynamicMember: \Rare.tint] = newValue } }
    public var markdown: String { get { self[dynamicMember: \RareText.markdown] } set { self[dynamicMember: \RareText.markdown] = newValue } }
    public var markdownInk: ColorRef? { get { self[dynamicMember: \RareText.markdownInk] } set { self[dynamicMember: \RareText.markdownInk] = newValue } }
    public var markdownLink: String { get { self[dynamicMember: \RareText.markdownLink] } set { self[dynamicMember: \RareText.markdownLink] = newValue } }
    public var truncation: UInt8 { get { self[dynamicMember: \RareText.truncation] } set { self[dynamicMember: \RareText.truncation] = newValue } }
    package var glyphRange: Value { get { self[dynamicMember: \RareText.glyphRange] } set { self[dynamicMember: \RareText.glyphRange] = newValue } }
    public var kerning: CGFloat { get { self[dynamicMember: \RareText.kerning] } set { self[dynamicMember: \RareText.kerning] = newValue } }
    public var linear: Value { get { self[dynamicMember: \RareControl.linear] } set { self[dynamicMember: \RareControl.linear] = newValue } }
    public var playback: Value { get { self[dynamicMember: \RareControl.playback] } set { self[dynamicMember: \RareControl.playback] = newValue } }

    private mutating func setFx(_ bit: UInt16, _ on: Bool) {
        if on { own(\.fx).v.flags |= bit } else if rare?.v.fx != nil { own(\.fx).v.flags &= ~bit }
    }
    private mutating func setMotion(_ bit: UInt8, _ on: Bool) {
        if on { own(\.motion).v.layerFlags |= bit } else if rare?.v.motion != nil { own(\.motion).v.layerFlags &= ~bit }
    }

    public var morphsText: Bool { (rare?.v.fx?.v.textTransitionFlags ?? 0) & 2 != 0 }
    public var keepsShownText: Bool { (rare?.v.fx?.v.textTransitionFlags ?? 0) & 1 != 0 }
    public var motionCurve: LoomCurve? { self[dynamicMember: \Rare.animation] > 0 ? self[dynamicMember: \RareMotion.animationCurve] : nil }
    public var pushesContent: Bool { rare?.v.fx?.v.contentTransition.hasPrefix("push") == true }
    public static let rightToLeftDirection: UInt8 = 2
    private var hasBoxShape: Bool {
        guard let b = rare else { return false }
        if let l = b.v.layout, l.v.corners != .null || l.v.borderSides != .null { return true }
        guard b.v.borderWidth > 0, let f = b.v.fx else { return false }
        return f.v.dash != .null && f.v.pathData.isEmpty
    }
    public var elastic: LoomElastic {
        get { rare?.v.control?.v.elastic ?? .both }
        set { own(\.control).v.elastic = newValue }
    }
    public var hasEffects: Bool { rare != nil && (hasNonShapeEffects || hasBoxShape) }

    public var hasNonShapeEffects: Bool {
        guard let f = rare?.v.fx else { return false }
        return f.v.preventsCapture || f.v.flags & 256 != 0 || Style.paints(f)
    }
    var paintsEffects: Bool { rare?.v.fx.map(Style.paints) == true || hasBoxShape }
    static func paints(_ f: StyleBox<RareFx>) -> Bool {
        f.v.shader != .null || f.v.gradient != .null || f.v.shadowStyle != .null || f.v.blur > 0 || f.v.rotation3D != .null || (f.v.mask != .null && f.v.mask != .string("row") && f.v.mask != .string("thumb")) || f.v.cube != .null || !f.v.pathData.isEmpty || surface(f)
    }
    public var hasSurface: Bool { rare?.v.fx.map(Style.surface) == true }
    static func surface(_ f: StyleBox<RareFx>) -> Bool {
        f.v.flags & 255 != 0 || f.v.particles != .null || f.v.transform != .null || f.v.anchor != .null || !f.v.blend.isEmpty || f.v.backdrop != .null
            || f.v.stroke != .null || f.v.dash != .null || !f.v.lineCap.isEmpty || !f.v.lineJoin.isEmpty || !f.v.fillRule.isEmpty || f.v.maskContent
    }
    public var flightTargetId: String? {
        let id: String?
        switch self.flightTarget {
        case let .string(name): id = name
        case let .record(fields): id = fields["id"]?.asString
        default: id = nil
        }
        return id?.isEmpty == false ? id : nil
    }
    public var needsLayer: Bool {
        if background != nil || opacity < 1 || clip { return true }
        guard let b = rare else { return false }
        if flightTargetId != nil || b.v.rowPin != .null || b.v.scrollPath != .null { return true }
        if b.v.borderWidth > 0 || b.v.shadow > 0 || b.v.scale != 1 || b.v.scaleX != 1 || b.v.scaleY != 1 || b.v.rotation != 0 || b.v.offsetX != 0 || b.v.offsetY != 0 || b.v.animation > 0 { return true }
        if let i = b.v.interact, i.v.pressColor != nil || i.v.hoverColor != nil || i.v.ripple != nil || i.v.pressScale != 1 { return true }
        if let m = b.v.motion, m.v.layerFlags != 0 || (!m.v.transition.isEmpty && m.v.transition != "none") || m.v.keyframes != nil || m.v.zIndex != 0 { return true }
        if let f = b.v.fx, !f.v.contentTransition.isEmpty || f.v.flags & 512 != 0 || f.v.body != .null || f.v.physics != .null || f.v.joint != .null || f.v.panel3d != .null { return true }
        if let c = b.v.control, c.v.glassGroup >= 0 || c.v.onReveal != nil && c.v.reveal != .null { return true }
        return hasEffects
    }
    public var stepCount: Int { self.steps.asList?.count ?? 0 }
    public var stepsTitled: Bool {
        guard let list = self.steps.asList else { return false }
        return list.contains {
            if case let .record(r) = $0 { return r["title"] != nil }
            return true
        }
    }

    public var rawText = ""
    public var text: String {
        get {
            if !rawText.isEmpty { return rawText }
            let s = self.spans
            return s.isNull ? "" : LoomSpans.plainText(s)
        }
        set { rawText = newValue }
    }
    public var spacing: CGFloat? = nil
    public var align: Value = .null
    public var padding = Insets()
    public var width: CGFloat? = nil
    public var height: CGFloat? = nil
    public var maxWidth: CGFloat? = nil
    public var maxHeight: CGFloat? = nil
    public var grow: CGFloat = 0
    public var background: ColorRef? = nil
    public var foreground: ColorRef? = nil
    public var cornerRadius: CGFloat = 0
    public var opacity: CGFloat = 1
    public var font = FontSpec()
    public var fontSet = false
    public var lineLimit = 0
    public var textAlign: Align = .start
    public var naturalTextAlignment = false
    public var image = ""
    public var value: Double = 0
    public var onTap: Int32? = nil
    public var binding: Int32? = nil
    public var hidden = false
    public var clip = false
    public var disabled = false

    public init() {}

    package static func applyInherited(_ key: PropKey, _ v: Value, font: inout FontSpec, fontSet: inout Bool, foreground: inout ColorRef?) {
        switch key {
        case .foreground: foreground = ColorRef.operand(v); return
        case .font:
            if let size = v.asDouble, v.asString == nil { font.size = size.isFinite ? CGFloat(min(max(size, 0), 1000)) : nil } else { font.style = v == .null ? nil : v.text }
        case .fontSize: font.size = finite(v).map { min(max($0, 0), 1000) }
        case .fontWeight: font.weight = v == .null ? nil : v.text
        case .fontDesign: font.design = FontSpec.designCode(v)
        case .fontFeatures: font.featureSet = LoomFontFeatures.set(of: v)
        case .monospaced:
            if v.asString == "digits" { font.monospaced = false; font.digits = true }
            else { font.monospaced = v == .null ? nil : v.isTruthy; font.digits = nil }
        case .lineHeight, .lineHeightPoints:
            font.lineHeightBits = FontSpec.encodeLineHeight(v.asDouble ?? .nan, points: key == .lineHeightPoints, positive: true)
        default: return
        }
        fontSet = true
    }

    private static func edges(_ key: PropKey, _ v: Value, _ current: Insets) -> Insets {
        let n = finite(v) ?? 0
        var e = current
        switch key {
        case .padding: return Insets(top: n, leading: n, bottom: n, trailing: n)
        case .paddingH: (e.leading, e.trailing) = (n, n)
        case .paddingV: (e.top, e.bottom) = (n, n)
        case .paddingTop: e.top = n
        case .paddingBottom: e.bottom = n
        case .paddingLeading: e.leading = n
        case .paddingTrailing: e.trailing = n
        default: break
        }
        return e
    }

    private static func count(_ key: PropKey, _ v: Value) -> Int {
        key == .columns ? min(max(v.asInt ?? 2, 1), 64) : max(v.asInt ?? (key == .placeholderLines ? 1 : 0), 0)
    }

    private static func coordinate(_ v: Double, length: Bool) -> CGFloat? {
        v.isFinite ? CGFloat(min(max(v, -1e7), 1e7)) : length && !v.isNaN ? (v > 0 ? .infinity : -1e7) : nil
    }

    private static func extent(_ v: Value) -> (CGFloat?, CGFloat?) {
        if case let .string(text) = v {
            if text.hasSuffix("%"), let n = Double(text.dropLast()), n.isFinite, n >= 0 { return (nil, CGFloat(min(n, 1000) / 100)) }
            if text == "infinity" || text == "fill" || text == "inf" { return (.infinity, nil) }
        }
        return (v.asDouble.flatMap { coordinate($0, length: true) }, nil)
    }

    static func percent(_ v: Value) -> CGFloat? { extent(v).1 }
    static func length(_ v: Value) -> CGFloat? { extent(v).0 }

    static func number(_ v: Value) -> Double? { v.asDouble.flatMap { $0.isNaN ? nil : $0 } }
    static func finite(_ v: Value) -> CGFloat? { v.asDouble.flatMap { coordinate($0, length: false) } }

    package mutating func apply(_ key: PropKey, _ v: Value, vectors: [LoomVector] = []) {
        switch key {
        case .text: text = v.text
        case .spacing: spacing = Style.finite(v)
        case .align: align = v
        case .padding, .paddingH, .paddingV, .paddingTop, .paddingBottom, .paddingLeading, .paddingTrailing:
            padding = Style.edges(key, v, padding)
        case .width: width = Style.length(v)
        case .height: height = Style.length(v)
        case .maxWidth: maxWidth = Style.length(v)
        case .minHeight: self.minHeight = Style.length(v)
        case .maxHeight: maxHeight = Style.length(v)
        case .grow: grow = Style.finite(v) ?? (v.isTruthy ? 1 : 0)
        case .background: background = ColorRef(v)
        case .tint: self.tint = ColorRef(v)
        case .cornerRadius: cornerRadius = Style.finite(v) ?? 0
        case .borderColor: self.borderColor = ColorRef.operand(v)
        case .borderWidth: self.borderWidth = Style.finite(v) ?? 0
        case .opacity: opacity = Style.finite(v) ?? 1
        case .shadow: self.shadow = Style.finite(v) ?? 0
        case .foreground, .font, .fontSize, .fontWeight, .monospaced, .fontDesign, .fontFeatures, .lineHeight, .lineHeightPoints:
            Style.applyInherited(key, v, font: &font, fontSet: &fontSet, foreground: &foreground)
        case .lineLimit: lineLimit = Style.count(key, v)
        case .textAlign:
            let name = v.text
            textAlign = name == "center" || name == "middle" ? .center : name == "trailing" || name == "bottom" || name == "end" ? .end : name == "stretch" || name == "fill" ? .stretch : .start
            naturalTextAlignment = name == "natural"
        case .image: image = v.text
        case .value: value = Style.number(v) ?? 0
        case .minValue: self.minValue = Style.number(v) ?? 0
        case .maxValue: self.maxValue = Style.number(v) ?? 1
        case .placeholder: self.placeholder = v.text
        case .columns: self.columns = Style.count(key, v)
        case .hidden: hidden = v.isTruthy
        case .clip: clip = v.isTruthy
        case .animation:
            let (duration, curve) = LoomCurve.parse(v)
            self.animation = duration
            if curve != nil || self.animationCurve != nil { self.animationCurve = curve }
        case .offsetX: uniqueBox(&rare).v.offsetX = Style.finite(v) ?? 0
        case .offsetY: uniqueBox(&rare).v.offsetY = Style.finite(v) ?? 0
        case .scale: uniqueBox(&rare).v.scale = Style.finite(v) ?? 1
        case .scaleX: uniqueBox(&rare).v.scaleX = Style.finite(v) ?? 1
        case .scaleY: uniqueBox(&rare).v.scaleY = Style.finite(v) ?? 1
        case .rotation: uniqueBox(&rare).v.rotation = Style.finite(v) ?? 0
        case .colorAnimation: setMotion(1, LoomCurve.parse(v).0 > 0)
        case .contentTransition:
            let name = v.text, fx = own(\.fx)
            fx.v.contentTransition = name
            fx.v.textTransitionFlags = name.isEmpty ? 1 : name == "textMorph" ? 3 : 0
        case .placeholderLines: self.placeholderLines = Style.count(key, v)
        case .rich: self.rich = v
        case .glassGroup: self.glassGroup = v == .null || v == .bool(false) ? -1 : max(Style.finite(v) ?? 0, 0)
        case .linear: self.linear = v
        case .playback: self.playback = v
        case .id: self.id = v.text
        case .accessibilityLabel: self.accessibilityLabel = v.text
        case .accessibilityRole: self.accessibilityRole = v.text
        case .accessibilityValue: self.accessibilityValue = v
        case .accessibilityHelp: self.accessibilityHelp = v.text
        case .accessibilitySelected: self.accessibilitySelected = v == .null ? nil : v.isTruthy
        case .accessibilityUnclippedFrame: self.accessibilityUnclippedFrame = v.isTruthy
        case .keyframes: self.keyframes = LoomKeyframes.parse(v)
        case .matchedGeometry: setMotion(2, !v.text.isEmpty)
        case .transition: self.transition = v.text
        case .zIndex: self.zIndex = Double.maximum(-1000, Double.minimum(v.asDouble ?? 0, 1000))
        case .aspect: self.aspect = Style.finite(v)
        case .strikethrough: self.strikethrough = v.isTruthy
        case .underline: self.underline = v.isTruthy
        case .strikeStyle: self.legacyStrike = v.asString == "legacy"
        case .selectable:
            self.selectable = v.isTruthy && v.asString != "never"
            self.selectWhole = v.asString == "all"
        case .disabled: disabled = v.isTruthy
        case .pressColor: self.pressColor = ColorRef(v)
        case .tapOnPress: self.tapOnPress = v.isTruthy
        case .moveDisabled: self.moveDisabled = v.isTruthy
        case .pressScale: self.pressScale = Style.finite(v) ?? 1
        case .hoverColor: self.hoverColor = ColorRef(v)
        case .ripple: self.ripple = ColorRef(v)
        case .pressOpacity: self.pressOpacity = Style.finite(v) ?? 0.6
        case .markdown:
            let options: LoomRecord?, custom: Value?, enabled: Bool
            switch v {
            case let .bool(on): (options, custom, enabled) = (nil, nil, on)
            case let .record(r): (options, custom, enabled) = (r, r["weight"], true)
            default: (options, custom, enabled) = (nil, v, true)
            }
            let name = !enabled ? "" : (options?["links"]?.isTruthy ?? false) ? "links" : custom?.text ?? "semibold"
            let ink = options?["color"].flatMap(ColorRef.init), link = options?["link"]?.text ?? ""
            let linkInk = options?["linkColor"].flatMap(ColorRef.init)
            if !name.isEmpty || ink != nil || !link.isEmpty || linkInk != nil || rare?.v.text != nil {
                let text = own(\.text)
                (text.v.markdown, text.v.markdownInk) = (name, ink)
                (text.v.markdownLink, text.v.markdownLinkInk) = (link, linkInk)
            }
        case .steps: self.steps = v
        case .markers: self.markers = v
        case .gradient: self.gradient = v
        case .shadowStyle: self.shadowStyle = v
        case .blur: self.blur = Style.finite(v) ?? 0
        case .alphaMorphology: setFx(1, v != .null)
        case .pointerTransform: setFx(2, v != .null)
        case .rotation3D: self.rotation3D = v
        case .mask: self.mask = v
        case .pathData: self.pathData = v.text
        case .particles: self.particles = v
        case .replicate: setFx(4, v != .null)
        case .transform: self.transform = v
        case .anchor: self.anchor = v
        case .blend: self.blend = v.text
        case .sampling: setFx(8, !v.text.isEmpty)
        case .layoutDirection:
            let d = v.text; self.layoutDirection = d == "leftToRight" || d == "ltr" ? 1 : d == "rightToLeft" || d == "rtl" ? 2 : 0
        case .flipsForRightToLeft: self.flipsForRightToLeft = v.isTruthy
        case .backdrop: self.backdrop = v
        case .stroke: self.stroke = v
        case .dash: self.dash = v
        case .lineCap: self.lineCap = v.text
        case .lineJoin: self.lineJoin = v.text
        case .fillRule: self.fillRule = v.text
        case .speed: setFx(16, (Style.finite(v) ?? 1) != 1)
        case .timeOffset: setFx(32, (Style.finite(v) ?? 0) != 0)
        case .beginTime: setFx(64, (Style.finite(v) ?? 0) != 0)
        case .scrub: setFx(128, !v.isNull)
        case .maskContent: self.maskContent = v.isTruthy
        case .preventsCapture: self.preventsCapture = v.isTruthy
        case .backface: setFx(256, !v.isNull && !v.isTruthy)
        case .cube: self.cube = v
        case .overlapping: self.overlapping = v.isTruthy
        case .fit: self.fit = v.isTruthy
        case .glassSize: self.glassSize = v.asString ?? ""
        case .pager: self.pager = v.isTruthy
        case .elastic: elastic = LoomElastic(v)
        case .lineWidth: self.lineWidth = v.asCoordinate
        case .knob: self.knob = Style.finite(v).flatMap { $0 > 0 ? $0 : nil }
        case .accessibilityAction: self.accessibilityAction = v.asList.map { $0.first?.text ?? "" } ?? v.text
        case .vertical: self.vertical = v.isTruthy
        case .aboveNatives:
            if case let .record(r) = v { self.aboveNatives = r["value"]?.isTruthy ?? true }
            else { self.aboveNatives = v.isTruthy }
        case .pixelSnap, .belowNatives, .bendsBottom: break
        case .scrollIndicators: self.scrollIndicators = v.isNull || v.isTruthy
        case .yieldsToControls: self.yieldsToControls = v.isTruthy
        case .takesFocus: self.declinesFocus = !v.isNull && !v.isTruthy
        case .dragThreshold: self.dragThreshold = Style.finite(v).map { max($0, 0) }
        case .longPressDelay: self.longPressDelay = Style.finite(v).map { Double(min(max($0, 0), 10)) }
        case .focusable: self.skipsTab = !v.isNull && !v.isTruthy
        case .busy: if v.isTruthy || self.busy { self.busy = v.isTruthy }
        case .hitThrough: self.hitThrough = v.isTruthy
        case .grayscale: if v.isTruthy || self.linearGray { self.linearGray = v.isTruthy }
        case .greyTint: if v.isTruthy || self.greyTint { self.greyTint = v.isTruthy }
        case .caretColor: if v != .null || self.caretColor != nil { self.caretColor = ColorRef(v) }
        case .morphRadius:
            switch v {
            case .int(let n): self.morphRadius = .double(Double(max(0, n)))
            case .double(let n): self.morphRadius = .double(n >= 0 ? n : 0)
            default:
                if v.isNull || v.isTruthy { self.morphRadius = .bool(true) }
                else if !self.morphRadius.isNull { self.morphRadius = .null }
            }
        case .windowPointerPress:
            let enabled = v.isNull || v.isTruthy
            if enabled || self.windowPointerPress { self.windowPointerPress = enabled }
        case .renderingMode: self.originalColors = v.asString == "original"
        case .holdsFirst:
            let holds = v.isNull || v.isTruthy
            if holds || self.holdsFirst { self.holdsFirst = holds }
        case .hitShape: self.roundHit = v.asString == "circle"
        case .stripWheel:
            self.stripWheel = v.isTruthy
            self.stripPassesWheel = v.asString == "pass"
        case .blocksPaging: self.blocksPaging = v.isTruthy
        case .swallowsScroll: self.swallowsScroll = v.isTruthy
        case .controlled: self.controlled = v.isTruthy
        case .scrollBinding: self.scrollBinding = v.asInt.flatMap { Int32(exactly: $0) }
        case .geometryBinding: self.geometryBinding = v.asInt.flatMap { Int32(exactly: $0) }
        case .menuPoint: self.menuPoint = v.isTruthy
        case .tapPoint: self.tapPoint = v.isTruthy
        case .hoverPoint: self.hoverPoint = v.isTruthy
        case .corners: self.corners = v
        case .borderSides: self.borderSides = v
        case .contentInsets: self.contentInsets = v
        case .scrollerInsets: self.scrollerInsets = v
        case .alignSelf: self.alignSelf = v
        case .spans:
            self.spans = v
            if !rawText.isEmpty { rawText = "" }
        case .contentMode: self.contentMode = v.text
        case .crossfade:
            var seconds = v
            var hosted = false
            if case let .record(r) = v {
                seconds = r["value"] ?? .null
                hosted = r["hosted"]?.isTruthy ?? false
            }
            let n = seconds.asDouble, boolean: Bool
            if case .bool = seconds { boolean = true } else { boolean = false }
            let duration = n.map { boolean ? ($0 != 0 ? 0.2 : 0) : Double.maximum($0, 0) } ?? 0.2
            if duration != 0 || hosted || rare?.v.text != nil {
                let text = own(\.text)
                text.v.crossfade = duration
                text.v.crossfadesHosted = hosted
            }
        case .counter:
            if case let .string(mode) = v { self.counter = mode } else { self.counter = v.isTruthy ? "numeric" : "" }
        case .roll: self.roll = v
        case .alongPath: self.alongPath = v
        case .shader: self.shader = v
        case .physics: self.physics = v
        case .body: self.body = v
        case .joint: self.joint = v
        case .scene3d: self.scene3d = v
        case .node3d: self.node3d = v
        case .panel3d: self.panel3d = v
        case .game: setFx(512, v != .null)
        case .sound: self.sound = v
        case .audio: self.audio = v
        case .snapshotSource: break
        case .reveal: self.reveal = v
        case .firstLineIndent: self.firstLineIndent = max(Style.finite(v) ?? 0, 0)
        case .kerning: self.kerning = min(max(Style.finite(v) ?? 0, -100), 100)
        case .glyphRange: self.glyphRange = v
        case .truncation:
            let t = v.text; self.truncation = t == "middle" ? 1 : t == "head" || t == "start" ? 2 : t == "balance" ? 3 : t == "clip" ? 4 : 0
        case .checkmark: self.checkmark = v.asString ?? ""
        case .hoverImage: self.hoverImage = v.text
        case .pressImage: self.pressImage = v.text
        case .hoverTint: self.hoverTint = ColorRef(v)
        case .pressTint: self.pressTint = ColorRef(v)
        case .cursor: self.cursor = v.text
        case .tooltip: self.tooltip = v.text
        case .secure: self.secure = v.isTruthy
        case .smoothFonts: self.smoothFonts = v.isTruthy
        case .hardEdges: self.hardEdges = v.isTruthy
        case .hold: self.hold = v.isTruthy
        case .offTint: self.offTint = ColorRef(v)
        case .disabledTint: self.disabledTint = ColorRef(v)
        case .limit: self.limit = Style.count(key, v)
        case .secretField: self.secretField = v.text
        case .secretText: self.secretText = v.text
        case .secretFormat: self.secretFormat = v.text
        case .allow: self.allow = v.text
        case .prefix: self.prefix = v.text
        case .suffix: self.suffix = v.text
        case .contentType: self.contentType = v.text
        case .dropKinds: self.dropKinds = DropKinds.parse(v)
        case .chartType: self.chartType = v.text
        case .chartOptions: self.chartOptions = v
        case .onAppear, .onDisappear, .onFlight, .rowSpacing: break
        case .minWidth, .minCellWidth, .cellHeight, .blobs, .glassWave, .priority, .justify, .position, .twist, .clockwise, .cancelIcon, .inset, .cutout, .animated, .force, .ceilShares, .alignsOverflow, .pixelCenter, .counterKerned, .counterReversed, .counterCount, .compact, .origin, .step, .loading, .rasterize, .svg, .loadMore, .series, .axisX, .chartRange, .chartVisible, .flightSource, .progress, .iconOffset, .badge, .margin, .marginH, .marginV, .marginTop, .marginBottom, .marginLeading, .marginTrailing: break
        case .flightTarget: self.flightTarget = v
        case .rowPin: self.rowPin = v
        case .scrollPath: self.scrollPath = v
        case .embedState: self.embedState = v
        case .symbol: self.symbol = v
        case .changeOf, .onChangeOf, .dragButton, .preservesTextSelectionOnPress, .selectionOnlyTextMenu: break
        case .onTap, .onChange, .onMenu, .onLink, .onTextAction, .onDrag, .onMove, .onLongPress, .onSwipe, .onHover, .onRemove, .onLimit, .submitKey, .onScrub, .onAccessibilityAction, .onAccessibilityPress, .onAccessibilityAdjust, .onReveal, .binding, .condition, .items, .key, .rowHeight, .sticky, .section, .onDrop, .onDropHover, .onPage, .onDoubleTap, .onMagnify, .onRotate, .onPress, .onScroll, .onLook, .onFocus, .onZoom, .onZoomOut: break
        }
    }
}

public enum DropKinds {
    public static let files: UInt8 = 1
    public static let image: UInt8 = 2
    public static let text: UInt8 = 4
    public static let all: UInt8 = 7
    public static let app: UInt8 = 8
    public static let names: [(String, UInt8)] = [("files", files), ("image", image), ("text", text), ("app", app)]

    public static func parse(_ v: Value) -> UInt8 {
        let bit: (Substring) -> UInt8 = { $0 == "files" || $0 == "file" ? files : $0 == "image" || $0 == "images" ? image : $0 == "text" || $0 == "string" ? text : $0 == "app" ? app : 0 }
        var mask: UInt8 = 0
        switch v {
        case let .string(s): for p in s.unicodeScalars.split(whereSeparator: { $0 == "," || $0 == " " }) { mask |= bit(Substring(p)) }
        case let .list(items): for item in items { if case let .string(s) = item { mask |= bit(s[...]) } }
        default: break
        }
        return mask == 0 ? all : mask
    }

    public static func list(_ mask: UInt8) -> Value {
        .list(names.filter { mask & $0.1 != 0 }.map { .string($0.0) })
    }
}

public enum LoomElastic: UInt8, Hashable {
    case both, top, bottom, none

    public init(_ v: Value) {
        let s = v.text; self = s == "none" || s == "off" || s == "false" ? .none : s == "top" || s == "leading" ? .top : s == "bottom" || s == "trailing" ? .bottom : .both
    }
}
