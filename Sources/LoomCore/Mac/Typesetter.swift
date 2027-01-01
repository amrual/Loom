import CLoomBridge
import Foundation
import LoomGeometry
#if canImport(AppKit)
import AppKit

public typealias LoomFont = CTFont

public struct LoomFontWeight: Hashable, Comparable {
    public let rawValue: CGFloat

    public init(rawValue: CGFloat) { self.rawValue = rawValue }

    public static let ultraLight = LoomFontWeight(rawValue: NSFont.Weight.ultraLight.rawValue)
    public static let thin = LoomFontWeight(rawValue: NSFont.Weight.thin.rawValue)
    public static let light = LoomFontWeight(rawValue: NSFont.Weight.light.rawValue)
    public static let regular = LoomFontWeight(rawValue: NSFont.Weight.regular.rawValue)
    public static let medium = LoomFontWeight(rawValue: NSFont.Weight.medium.rawValue)
    public static let semibold = LoomFontWeight(rawValue: NSFont.Weight.semibold.rawValue)
    public static let bold = LoomFontWeight(rawValue: NSFont.Weight.bold.rawValue)
    public static let heavy = LoomFontWeight(rawValue: NSFont.Weight.heavy.rawValue)
    public static let black = LoomFontWeight(rawValue: NSFont.Weight.black.rawValue)
    public static let boldItalic = medium

    public static func < (lhs: Self, rhs: Self) -> Bool { lhs.rawValue < rhs.rawValue }

    public var native: NSFont.Weight { NSFont.Weight(rawValue) }
}

public extension LoomFont {
    static var systemFontSize: CGFloat { NSFont.systemFontSize }

    static func systemFont(ofSize size: CGFloat) -> LoomFont { NSFont.systemFont(ofSize: size) as LoomFont }
    static func systemFont(ofSize size: CGFloat, weight: LoomFontWeight) -> LoomFont { NSFont.systemFont(ofSize: size, weight: weight.native) as LoomFont }
    static func boldSystemFont(ofSize size: CGFloat) -> LoomFont { NSFont.boldSystemFont(ofSize: size) as LoomFont }
    static func monospacedDigitSystemFont(ofSize size: CGFloat, weight: LoomFontWeight) -> LoomFont {
        NSFont.monospacedDigitSystemFont(ofSize: size, weight: weight.native) as LoomFont
    }
    static func monospacedSystemFont(ofSize size: CGFloat, weight: LoomFontWeight) -> LoomFont {
        if #available(macOS 10.15, *), let font = systemMonospaced(ofSize: size, weight: weight) { return font }
        return monospacedDigitSystemFont(ofSize: size, weight: weight)
    }
    static func named(_ name: String, size: CGFloat) -> LoomFont? { NSFont(name: name, size: size).map { $0 as LoomFont } }
    static func register(_ file: URL) { CTFontManagerRegisterFontsForURL(file as CFURL, .process, nil) }
    static func attribute(_ value: Any?) -> LoomFont? { (value as? NSFont).map { $0 as LoomFont } }

    static func loomMonospaced(ofSize size: CGFloat, weight: LoomFontWeight) -> LoomFont {
        if #available(macOS 10.15, *), let font = systemMonospaced(ofSize: size, weight: weight) { return font }
        return named(weight >= .semibold ? "Menlo-Bold" : "Menlo-Regular", size: size) ?? fixedPitch(ofSize: size) ?? systemFont(ofSize: size, weight: weight)
    }

    @available(macOS 10.15, *)
    private static func systemMonospaced(ofSize size: CGFloat, weight: LoomFontWeight) -> LoomFont? {
        LoomKeptFaces.monospaced.font { NSFont.monospacedSystemFont(ofSize: size, weight: weight.native) }
    }

    static func fixedPitch(ofSize size: CGFloat) -> LoomFont? { NSFont.userFixedPitchFont(ofSize: size).map { $0 as LoomFont } }

    var pointSize: CGFloat { native.pointSize }
    var fontName: String { native.fontName }
    var familyName: String? { native.familyName }
    var ascender: CGFloat { native.ascender }
    var lineAscent: CGFloat { CTFontGetAscent(self) }
    var lineDescent: CGFloat { CTFontGetDescent(self) }
    var descender: CGFloat { native.descender }
    var leading: CGFloat { native.leading }
    var capHeight: CGFloat { native.capHeight }
    var xHeight: CGFloat { native.xHeight }
    var underlinePosition: CGFloat { native.underlinePosition }
    var underlineThickness: CGFloat { native.underlineThickness }

    var isBold: Bool { CTFontGetSymbolicTraits(self).contains(.traitBold) }
    var isItalic: Bool { CTFontGetSymbolicTraits(self).contains(.traitItalic) }
    var isMonospaced: Bool { CTFontGetSymbolicTraits(self).contains(.traitMonoSpace) }

    internal static var hasNativeBaselineReference: Bool { true }
    internal var baselineLineHeight: CGFloat { floor(lineAscent + lineDescent) }
    internal var baselineCapHeight: CGFloat { CTFontGetCapHeight(self) }
    internal var baselineReferenceFont: LoomFont? { LoomFont.systemFont(ofSize: pointSize) }
    var weight: LoomFontWeight { LoomFontWeight(rawValue: (CTFontCopyTraits(self) as? [CFString: Any])?[kCTFontWeightTrait] as? CGFloat ?? 0) }

    package var hasItalicDescriptor: Bool { native.fontDescriptor.symbolicTraits.contains(.italic) }

    func italicized() -> LoomFont {
        LoomSlantedFaces.shared.slanted(self) {
            let descriptor = native.fontDescriptor
            return with(descriptor.withSymbolicTraits(descriptor.symbolicTraits.union(.italic)), size: pointSize)
        }
    }

    func designed(_ design: String, size: CGFloat) -> LoomFont {
        guard #available(macOS 10.15, *) else { return self }
        let system: NSFontDescriptor.SystemDesign
        switch design {
        case "rounded": system = .rounded
        case "serif": system = .serif
        default: system = .monospaced
        }
        return systemDesigned(system, size: size) ?? self
    }

    @available(macOS 10.15, *)
    private func systemDesigned(_ design: NSFontDescriptor.SystemDesign, size: CGFloat) -> LoomFont? {
        guard let descriptor = native.fontDescriptor.withDesign(design) else { return nil }
        return LoomKeptFaces.designed.font { NSFont(descriptor: descriptor, size: size) }
    }

    func featured(_ features: String, size: CGFloat) -> LoomFont {
        let settings: [[NSFontDescriptor.FeatureKey: Any]] = features.split(separator: ",").map {
            [NSFontDescriptor.FeatureKey(rawValue: kCTFontOpenTypeFeatureTag as String): String($0), NSFontDescriptor.FeatureKey(rawValue: kCTFontOpenTypeFeatureValue as String): 1]
        }
        return with(native.fontDescriptor.addingAttributes([.featureSettings: settings]), size: size)
    }

    func resized(_ size: CGFloat) -> LoomFont { with(native.fontDescriptor, size: size) }

    func loomRounded(size: CGFloat) -> LoomFont? {
        if #available(macOS 10.15, *) { return systemDesigned(.rounded, size: size) }
        return nil
    }

    var native: NSFont { self as NSFont }
    func with(_ descriptor: NSFontDescriptor, size: CGFloat) -> LoomFont { NSFont(descriptor: descriptor, size: size).map { $0 as LoomFont } ?? self }
}

extension LoomSymbolAvailability {
    static let system: LoomSymbolCache? = {
        guard #available(macOS 11.0, *) else { return nil }
        return LoomSymbolCache { NSImage(systemSymbolName: $0, accessibilityDescription: nil) != nil }
    }()
}

extension LoomKeptFaces {
    func font(_ make: () -> NSFont?) -> LoomFont? {
        resolve { autoreleasepool(invoking: make).map { $0 as LoomFont } }
    }
}
#endif

#if canImport(AppKit) && canImport(CoreText)
extension LoomTypesetter {
    public struct Lines {
        public let lines: [CTLine]
        public let width: CGFloat
        public let lineHeight: CGFloat
        public let spacing: CGFloat
        public let truncated: Bool
        package let stacking: LoomLabelStacking
        package var placed: (size: CGSize, origins: [CGPoint]) { LoomStackedLines.placement(lines, width: width, stacking: stacking) }
    }

    public struct Breaker {
        public let typesetter: CTTypesetter
        public let length: Int
        public let offset: Double
        private let textStart: Int
        private var wrapsLongProse = false
        private var text: NSAttributedString?

        public init(_ typesetter: CTTypesetter, length: Int, offset: Double = 0) {
            self.typesetter = typesetter
            self.length = length
            self.offset = offset
            textStart = 0
        }

        package static let tailLead = 16

        package init(tailOf text: NSAttributedString, from start: Int) {
            let tail = NSMutableAttributedString(attributedString: text.attributedSubstring(from: NSRange(location: start, length: text.length - start)))
            tail.addAttribute(CTRun.textStartKey, value: start, range: NSRange(location: 0, length: tail.length))
            typesetter = CTTypesetterCreateWithAttributedString(tail)
            length = text.length
            offset = 0
            textStart = start
            wrapsLongProse = Self.wrapsLongProse(tail)
            self.text = text
        }

        public init(_ text: NSAttributedString, offset: Double = 0) {
            self.init(CTTypesetterCreateWithAttributedString(text), length: text.length, offset: offset)
            wrapsLongProse = Self.wrapsLongProse(text)
            self.text = text
        }

        private static func wrapsLongProse(_ text: NSAttributedString) -> Bool {
            guard text.length >= 128 else { return false }
            var result = true
            text.enumerateAttribute(.paragraphStyle, in: NSRange(location: 0, length: text.length)) { value, _, stop in
                guard value != nil, (value as? NSParagraphStyle)?.lineBreakMode != .byWordWrapping else { return }
                result = false
                stop.pointee = true
            }
            return result
        }

        public func suggestedCount(at start: Int, width: CGFloat) -> Int {
            CTTypesetterSuggestLineBreak(typesetter, start - textStart, Double(width))
        }

        public func count(at start: Int, width: CGFloat) -> Int {
            max(1, suggestedCount(at: start, width: width))
        }

        public func clusterEnd(at start: Int, width: CGFloat) -> Int {
            start + max(1, CTTypesetterSuggestClusterBreak(typesetter, start - textStart, Double(width))) - 1
        }

        public func line(at start: Int, count: Int, offset: Double? = nil) -> CTLine {
            CTTypesetterCreateLineWithOffset(typesetter, CFRange(location: start - textStart, length: count), offset ?? self.offset)
        }

        public func rest(at start: Int, offset: Double? = nil) -> CTLine {
            line(at: start, count: length - start, offset: offset)
        }

        package struct Laid {
            package let lines: [CTLine]
            package let rows: [LoomStackedRow]
            package let boxes: [LoomBlockBackdrop]
            package let source: CTLine?
            package let found: LoomStacked
        }

        package func lay(_ ask: LoomLabelAsk, exact: Bool = false, hardBreaks: Bool = true,
                         options: [LoomBlockOptions] = [], blocks: [LoomLayoutBlock] = [],
                         known: [CTLine] = [], keeping previous: Laid? = nil, onlyLines: Bool = false,
                         makeMark: (_ at: Int, _ styled: Bool) -> CTLine? = { _, _ in nil }) -> Laid? {
            guard let text else { return nil }
            let stackedAsk = LoomStackedAsk(label: ask, first: textStart, exact: exact, hardBreaks: hardBreaks, prose: wrapsLongProse)
            var mark: CTLine?
            var knownLines = known
            var rowCount = options.isEmpty ? 0 : (options[0].limit > 0 ? options[0].limit : max(1, min(text.length, 64)))
            if ask.cutsOnlyWhenTextRemains, !onlyLines {
                let remaining = max(0, text.length - ask.start)
                rowCount = ask.above + min(remaining, ask.stack.limit > 0 ? ask.stack.limit : remaining)
            }
            var rows = [LoomStackedRow](repeating: LoomStackedRow(), count: rowCount)
            if let previous { rows.replaceSubrange(0..<ask.above, with: previous.rows.prefix(ask.above)) }
            var boxCount = blocks.count
            while true {
                let spans = knownLines.map { line -> LoomLineSpan in
                    let range = line.characterRange
                    return LoomLineSpan(start: range.location, length: range.length)
                }
                var boxes = [LoomBlockBackdrop](repeating: LoomBlockBackdrop(), count: boxCount)
                var found = LoomStacked()
                guard let raw = loom_label_stacked(text, typesetter, LoomTypesetter.Mark.filler, mark,
                                                   knownLines.isEmpty ? nil : knownLines as CFArray, spans, spans.count, stackedAsk,
                                                   options, options.count, blocks, blocks.count, &rows, rows.count, &boxes, boxes.count,
                                                   &found) as [AnyObject]? else { return nil }
                var made = raw.map { $0 as! CTLine }
                if found.wantsMark {
                    guard mark == nil, let created = makeMark(found.markAt, found.markStyled) else { return nil }
                    mark = created
                    if !made.isEmpty { knownLines.append(contentsOf: made) }
                    continue
                }
                if found.isShort, !onlyLines {
                    let count = made.count - (found.hasSource ? 1 : 0)
                    if rows.count < ask.above + count {
                        rows.append(contentsOf: repeatElement(LoomStackedRow(), count: ask.above + count - rows.count))
                    }
                    boxCount = max(boxCount, found.boxes)
                    knownLines = made
                    continue
                }
                let source = found.hasSource && !made.isEmpty ? made.removeLast() : nil
                if let previous { made.insert(contentsOf: previous.lines.prefix(ask.above), at: 0) }
                return Laid(lines: made, rows: Array(rows.prefix(made.count)),
                            boxes: Array(boxes.prefix(found.boxes)), source: source, found: found)
            }
        }
    }

    public struct Text {
        public let runs: [Run]
        public let bridged: NSAttributedString

        public init(_ runs: [Run]) {
            self.runs = runs
            let storage = NSMutableAttributedString()
            for run in runs {
                var attributes: [NSAttributedString.Key: Any] = [:]
                if let font = run.font { attributes[.font] = font }
                if run.kern != 0 { attributes[.kern] = run.kern }
                if run.token { attributes[Text.tokenKey] = true }
                storage.append(NSAttributedString(string: run.text, attributes: attributes))
            }
            bridged = storage
        }

        public init(_ string: String, font: LoomFont? = nil, kern: CGFloat = 0) {
            self.init([Run(string, font: font, kern: kern)])
        }

        static let tokenKey = NSAttributedString.Key("LoomTextMeasureTruncationToken")
        static let mark = Mark(token: tokenKey)

        public static func isToken(_ run: CTRun) -> Bool {
            (CTRunGetAttributes(run) as NSDictionary)[tokenKey.rawValue] != nil
        }

        public var length: Int { bridged.length }
        public var string: String { bridged.string }
        public var font: LoomFont? { runs.first?.font }
        public var size: CGSize { bridged.size() }
        public var line: CTLine { CTLineCreateWithAttributedString(bridged) }
        public var typesetter: CTTypesetter { CTTypesetterCreateWithAttributedString(bridged) }

        public var layoutSize: CGSize { containerSize(width: .greatestFiniteMagnitude) }

        public func containerSize(width: CGFloat) -> CGSize {
            LoomTypesetter.containerSize(bridged, width: width)
        }

        public func containerSize(in container: NSTextContainer) -> CGSize {
            LoomTypesetter.containerSize(bridged, in: container)
        }

        public func containerLayout(width: CGFloat) -> (size: CGSize, lastLine: NSRange?) {
            LoomTypesetter.containerLayout(bridged, in: NSTextContainer(size: CGSize(width: width, height: .greatestFiniteMagnitude)))
        }

    }

    public static func line(_ string: String, font: LoomFont? = nil, kern: CGFloat = 0) -> CTLine {
        Text(string, font: font, kern: kern).line
    }

    public static func line(_ text: NSAttributedString) -> CTLine { CTLineCreateWithAttributedString(text) }

    package static func breaker(_ text: NSAttributedString) -> Breaker { Breaker(text) }

    private static let spacerLock = NSLock()
    private static var spacers: [LoomTextSpacer] = []
    private static var spacerIndices: [LoomTextSpacer: Int] = [:]

    private static func spacer(at index: Int) -> LoomTextSpacer { spacerLock.withLock { spacers[index - 1] } }

    package static let spacerKey = NSAttributedString.Key(kCTRunDelegateAttributeName as String)

    package static func field(_ spacer: LoomTextSpacer) -> Any? {
        let index = spacerLock.withLock { () -> Int in
            if let index = spacerIndices[spacer] { return index }
            spacers.append(spacer)
            spacerIndices[spacer] = spacers.count
            return spacers.count
        }
        var callbacks = CTRunDelegateCallbacks(version: kCTRunDelegateVersion1, dealloc: { _ in },
                                               getAscent: { LoomTypesetter.spacer(at: Int(bitPattern: $0)).ascent },
                                               getDescent: { LoomTypesetter.spacer(at: Int(bitPattern: $0)).descent },
                                               getWidth: { LoomTypesetter.spacer(at: Int(bitPattern: $0)).width })
        return CTRunDelegateCreate(&callbacks, .init(bitPattern: index))
    }

    public static func containerSize(_ text: NSAttributedString, width: CGFloat) -> CGSize {
        containerSize(text, in: NSTextContainer(size: CGSize(width: width, height: .greatestFiniteMagnitude)))
    }

    public static func containerSize(_ text: NSAttributedString, in container: NSTextContainer) -> CGSize {
        containerLayout(text, in: container).size
    }

    static func containerLayout(_ text: NSAttributedString, in container: NSTextContainer) -> (size: CGSize, lastLine: NSRange?) {
        let storage = NSTextStorage(attributedString: text)
        let manager = NSLayoutManager()
        manager.addTextContainer(container)
        storage.addLayoutManager(manager)
        manager.glyphRange(forBoundingRect: CGRect(origin: .zero, size: container.size), in: container)
        let size = manager.usedRect(for: container).size
        let glyphs = manager.numberOfGlyphs
        guard glyphs > 0 else { return (size, nil) }
        var lineGlyphs = NSRange(location: 0, length: 0)
        _ = manager.lineFragmentRect(forGlyphAt: glyphs - 1, effectiveRange: &lineGlyphs)
        return (size, manager.characterRange(forGlyphRange: lineGlyphs, actualGlyphRange: nil))
    }

    public static func truncate(_ original: CTLine, maxWidth: CGFloat, truncation: CTLineTruncationType,
                                token: () -> CTLine) -> (line: CTLine, truncated: Bool) {
        guard lineWidth(original) > maxWidth else { return (original, false) }
        let ellipsis = token()
        return (CTLineCreateTruncatedLine(original, Double(maxWidth), truncation, ellipsis) ?? ellipsis, true)
    }

    package static func truncated(_ line: CTLine, width: CGFloat, truncation: CTLineTruncationType, token: CTLine) -> CTLine? {
        lineWidth(line) > width ? CTLineCreateTruncatedLine(line, Double(width), truncation, token) : line
    }

    public static func lineWidth(_ line: CTLine) -> CGFloat {
        CGFloat(CTLineGetTypographicBounds(line, nil, nil, nil) - CTLineGetTrailingWhitespaceWidth(line))
    }

    public static func lineHeight(_ font: LoomFont) -> (height: CGFloat, spacing: CGFloat) {
        let height = LoomTextBaseline.lineHeight(font)
        return (height, LoomTextBaseline.spacing(lineHeight: height))
    }

    package struct Mark {
        static let filler = "m" as CFString
        let token: NSAttributedString.Key, ink: NSAttributedString.Key?

        package init(token: NSAttributedString.Key, ink: NSAttributedString.Key? = nil) {
            (self.token, self.ink) = (token, ink)
        }
    }

    package static func lines(_ text: NSAttributedString, maxWidth: CGFloat, lineLimit: Int?, truncation: CTLineTruncationType,
                              mode: LoomTextLineMode = .standard, exact: Bool = false, endsAtHardBreak: Bool = true,
                              alignment: LoomTextAlignment? = nil, alignsToSystemBaseline: Bool = true,
                              mark: Mark, kern: CGFloat = 0, fallback: Any? = nil) -> Lines? {
        guard text.length > 0, let font = LoomFont.attribute(text.attribute(.font, at: 0, effectiveRange: nil)) else { return nil }
        let height = LoomTextBaseline.lineHeight(font), spacing = LoomTextBaseline.spacing(lineHeight: height)
        let lift = alignment != nil && mode != .compact && alignsToSystemBaseline ? LoomTextBaseline.lift(font, lineHeight: height, spacing: spacing) : 0
        var ask = LoomLabelAsk()
        (ask.length, ask.width, ask.height, ask.spacing, ask.lift) = (-1, Double(maxWidth), Double(height), Double(spacing), Double(lift))
        ask.stack = LoomLabelStack(limit: lineLimit ?? 0, mode: mode.rawValue)
        (ask.alignment, ask.truncation) = (alignment?.rawValue ?? 0, truncation == .middle ? 1 : truncation == .start ? 2 : 0)
        guard let laid = Breaker(text).lay(ask, exact: exact, hardBreaks: endsAtHardBreak, makeMark: { index, styled in
            var attributes: [NSAttributedString.Key: Any]
            if styled, mark.ink != nil {
                attributes = text.attributes(at: index, effectiveRange: nil)
                attributes[mark.token] = true
            } else {
                attributes = [mark.token: true, .font: font]
                if kern != 0 { attributes[.kern] = kern }
                if let ink = mark.ink, let fallback {
                    attributes[ink] = text.attribute(ink, at: index, effectiveRange: nil) ?? fallback
                }
            }
            return CTLineCreateWithAttributedString(NSAttributedString(string: "…", attributes: attributes))
        }) else { return nil }
        return Lines(lines: laid.lines, width: CGFloat(laid.found.width), lineHeight: height, spacing: spacing,
                     truncated: laid.found.truncated, stacking: laid.found.stacking)
    }
}

public typealias LoomShapedLine = CTLine
public typealias LoomLineTruncation = CTLineTruncationType

extension LoomFont {
    package func outline(of glyph: CGGlyph) -> CGPath? { CTFontCreatePathForGlyph(self, glyph, nil) }
}

extension CTLine: LoomLineGeometry, LoomFlowLine {
    private var runs: [CTRun] { CTLineGetGlyphRuns(self) as! [CTRun] }

    public var flowWidth: CGFloat { LoomTypesetter.lineWidth(self) }
    public var flowsRightToLeft: Bool { containsRightToLeft }

    fileprivate var textStart: Int {
        guard CTLineGetStringRange(self).location >= LoomTypesetter.Breaker.tailLead else { return 0 }
        let runs = CTLineGetGlyphRuns(self) as NSArray
        return runs.count > 0 ? (runs.object(at: 0) as AnyObject as! CTRun).textStart : 0
    }

    package var characterRange: NSRange {
        let range = CTLineGetStringRange(self)
        return NSRange(location: range.location + textStart, length: range.length)
    }

    package var metrics: LoomLineMetrics { measured(trailing: CTLineGetTrailingWhitespaceWidth(self)) }
    package var heights: LoomLineMetrics { measured(trailing: 0) }
    private func measured(trailing: Double) -> LoomLineMetrics {
        var ascent: CGFloat = 0
        var descent: CGFloat = 0
        var leading: CGFloat = 0
        let width = CTLineGetTypographicBounds(self, &ascent, &descent, &leading)
        return LoomLineMetrics(width: CGFloat(width), trailingWhitespace: CGFloat(trailing), ascent: ascent, descent: descent, leading: leading)
    }

    package var startsRightToLeft: Bool {
        runs.first.map { CTRunGetStatus($0).contains(.rightToLeft) } ?? false
    }

    package var containsRightToLeft: Bool {
        runs.contains { CTRunGetStatus($0).contains(.rightToLeft) }
    }

    package static let tokenKey = NSAttributedString.Key("LoomTruncationToken")

    package var mixesDirections: Bool {
        let runs = CTLineGetGlyphRuns(self)
        guard CFArrayGetCount(runs) > 1, let runs = runs as? [CTRun], let first = runs.first else { return false }
        let direction = CTRunGetStatus(first).contains(.rightToLeft)
        return runs.dropFirst().contains { CTRunGetStatus($0).contains(.rightToLeft) != direction }
    }

    package var runsLeftToRight: Bool {
        !runs.contains { !CTRunGetStatus($0).isDisjoint(with: [.rightToLeft, .nonMonotonic]) }
    }

    package var glyphCount: Int { CTLineGetGlyphCount(self) }

    package var directionRuns: [LoomLineRun] {
        let start = textStart
        return runs.map { run in
            LoomLineRun(range: run.characterRange(from: start), extent: run.extent(of: 0..<run.glyphCount), isRightToLeft: run.isRightToLeft, isToken: run.isToken)
        }
    }

    package func directionRuns(splitAt borders: [Int]) -> [LoomLineRun] {
        let start = textStart
        return runs.flatMap { run in
            let units = run.characterRange(from: start)
            let cuts = borders.compactMap { border in run.glyph(startingAt: border, from: start).map { (unit: border, glyph: $0) } }
            return zip([(unit: units.location, glyph: 0)] + cuts, cuts + [(unit: NSMaxRange(units), glyph: run.glyphCount)]).map { start, end in
                LoomLineRun(range: NSRange(location: start.unit, length: end.unit - start.unit), extent: run.extent(of: start.glyph..<end.glyph),
                            isRightToLeft: run.isRightToLeft, isToken: run.isToken)
            }
        }
    }

    package func keepsGlyphs(recoloredAt borders: [Int], in text: NSString) -> Bool {
        let units = characterRange, inside = borders.filter { NSLocationInRange($0, units) }
        guard !inside.isEmpty else { return true }
        if units.location > 0 {
            let before = text.character(at: units.location - 1)
            guard before == 0x20 || before == 0x0A || before >= 0x3000 else { return false }
        }
        let start = textStart
        return runs.allSatisfy { run in
            let units = run.characterRange(from: start)
            return inside.allSatisfy { $0 <= units.location || $0 >= NSMaxRange(units) || run.glyph(startingAt: $0, from: start) != nil } || run.isToken
        }
    }

    package var contextColorStart: Int? {
        for run in runs {
            let attributes = CTRunGetAttributes(run) as NSDictionary
            if attributes.object(forKey: kCTForegroundColorFromContextAttributeName) != nil { return run.characterRange.location }
        }
        return nil
    }

    package func caret(at index: Int) -> LoomLineCaret {
        var secondary: CGFloat = 0
        let primary = CTLineGetOffsetForStringIndex(self, index - textStart, &secondary)
        return LoomLineCaret(primary: primary, secondary: secondary)
    }

    package func runEdge(at index: Int) -> CGFloat? {
        let index = index - textStart, runs = CTLineGetGlyphRuns(self) as NSArray
        let low = (0..<runs.count).prefixEnd { CTRunGetStringRange(runs[$0] as! CTRun).location < index }
        guard low < runs.count else { return nil }
        let run = runs[low] as! CTRun
        guard CTRunGetStringRange(run).location == index, run.placesGlyphsPlainly else { return nil }
        if low > 0 {
            let previous = runs[low - 1] as! CTRun
            let range = CTRunGetStringRange(previous)
            guard range.location + range.length == index, previous.placesGlyphsPlainly, !previous.kerns(CTRunGetGlyphCount(previous) - 1) else { return nil }
        }
        var first: CFIndex = 0
        CTRunGetStringIndices(run, CFRange(location: 0, length: 1), &first)
        guard first == index else { return nil }
        var position = CGPoint.zero
        CTRunGetPositions(run, CFRange(location: 0, length: 1), &position)
        return position.x
    }

    package func edge(insideRunAt index: Int) -> CGFloat? {
        let start = textStart
        for run in runs {
            guard let glyph = run.glyph(startingAt: index, from: start), glyph > 0 else { continue }
            guard !run.kerns(glyph - 1) else { return nil }
            var origin = CGPoint.zero
            CTRunGetPositions(run, CFRange(location: glyph, length: 1), &origin)
            return origin.x
        }
        return nil
    }

    package func hit(at x: CGFloat) -> (character: Int, glyph: Int?) { (character(at: CGPoint(x: x, y: 0)), glyphIndex(at: x)) }

    package struct Spot {
        fileprivate let line: CTLine
        fileprivate let range: NSRange
        fileprivate var known: LoomLineExtent?? = nil
        package var start: LoomLineCaret { line.caret(at: range.location) }
        package var end: LoomLineCaret { line.caret(at: NSMaxRange(range)) }
        package var ink: LoomLineExtent? { known ?? line.glyphExtent(of: range) }
    }

    package static func spots(_ asks: [(line: CTLine, range: NSRange, ink: Bool)]) -> LazyMapSequence<[(line: CTLine, range: NSRange, ink: Bool)], Spot> {
        asks.lazy.map { Spot(line: $0.line, range: $0.range) }
    }

    package static func inked(_ asks: [(line: CTLine, ranges: [NSRange])]) -> [Spot] {
        asks.flatMap { line, ranges in zip(ranges, line.glyphExtents(of: ranges)).map { Spot(line: line, range: $0, known: $1) } }
    }

    package static func offsets(_ asks: [(line: CTLine, range: NSRange)], in text: NSString) -> LazyMapSequence<[(line: CTLine, range: NSRange)], (start: CGFloat, end: CGFloat)> {
        asks.lazy.map { $0.line.offsets(of: $0.range, in: text) }
    }

    package func character(at point: CGPoint) -> Int {
        let index = CTLineGetStringIndexForPosition(self, point)
        return index == kCFNotFound ? index : index + textStart
    }

    package func glyphIndex(at x: CGFloat) -> Int? {
        runs.lazy.filter { !$0.isToken }.flatMap(\.glyphs).first { x >= $0.x && x < $0.x + $0.advance }?.index
    }

    package func pen(flush: CGFloat, width: CGFloat) -> CGFloat {
        CGFloat(CTLineGetPenOffsetForFlush(self, flush, Double(width)))
    }

    package func glyphExtent(of range: NSRange) -> LoomLineExtent? { glyphExtents(of: [range])[0] }

    package func glyphExtents(of ranges: [NSRange]) -> [LoomLineExtent?] {
        var extents = [LoomLineExtent?](repeating: nil, count: ranges.count)
        let start = textStart
        for run in runs {
            let runRange = run.characterRange(from: start)
            let count = CTRunGetGlyphCount(run)
            let touched = ranges.indices.filter { runRange.location < NSMaxRange(ranges[$0]) && NSMaxRange(runRange) > ranges[$0].location }
            guard count > 0, !touched.isEmpty else { continue }
            let glyphs = CFRange(location: 0, length: count)
            let indices = run.stringIndices(from: start)
            var positions = [CGPoint](repeating: .zero, count: count)
            var advances = [CGSize](repeating: .zero, count: count)
            CTRunGetPositions(run, glyphs, &positions)
            CTRunGetAdvances(run, glyphs, &advances)
            for index in touched {
                for glyph in 0 ..< count where NSLocationInRange(indices[glyph], ranges[index]) {
                    let left = positions[glyph].x
                    let part = LoomLineExtent(minX: left, maxX: left + advances[glyph].width)
                    extents[index] = extents[index].map { $0.union(part) } ?? part
                }
            }
        }
        return extents
    }
}

private extension CTRun {
    var placesGlyphsPlainly: Bool {
        guard CTRunGetGlyphCount(self) > 0, CTRunGetStatus(self).isEmpty else { return false }
        return (CTRunGetAttributes(self) as NSDictionary)[CTLine.tokenKey.rawValue] == nil
    }

    func kerns(_ index: Int) -> Bool {
        let attributes = CTRunGetAttributes(self) as NSDictionary
        guard attributes[kCTKernAttributeName] == nil, attributes[kCTTrackingAttributeName] == nil, let font else { return true }
        let place = CFRange(location: index, length: 1)
        var glyph = CGGlyph()
        var advance = CGSize.zero, nominal = CGSize.zero
        CTRunGetGlyphs(self, place, &glyph)
        CTRunGetAdvances(self, place, &advance)
        CTFontGetAdvancesForGlyphs(font, .horizontal, &glyph, &nominal, 1)
        return abs(advance.width - nominal.width) > 0.0001
    }
}

extension CTLine {
    package func draw(in context: CGContext, at origin: CGPoint) {
        context.textPosition = origin
        CTLineDraw(self, context)
    }

    package func offsets(of range: NSRange, in text: NSString) -> (start: CGFloat, end: CGFloat) {
        GlyphCarets(self, text: text).offsets(from: range.location, to: NSMaxRange(range))
            ?? (caret(at: range.location).primary, caret(at: NSMaxRange(range)).primary)
    }

    package func leftToRightSpan(of range: NSRange, in text: NSString) -> ClosedRange<CGFloat>? {
        GlyphCarets(self, text: text).offsets(from: range.location, to: NSMaxRange(range), onlyLeftToRight: true)
            .map { min($0.start, $0.end)...max($0.start, $0.end) }
    }

    package func draw(in context: CGContext, at origin: CGPoint, ink: (NSDictionary) -> CGColor) {
        var glyphs: [CGGlyph] = []
        var positions: [CGPoint] = []
        for run in runs {
            guard let font = run.font else {
                run.draw(in: context, at: origin)
                continue
            }
            let count = run.glyphCount, fill = ink(run.attributes)
            guard count > 0, fill.alpha > 0 else { continue }
            if glyphs.count < count {
                glyphs = [CGGlyph](repeating: 0, count: count)
                positions = [CGPoint](repeating: .zero, count: count)
            }
            run.read(&glyphs, &positions)
            context.textPosition = origin
            context.setFillColor(fill)
            CTFontDrawGlyphs(font, glyphs, positions, count, context)
        }
    }

    package var typographicBounds: CGRect { CTLineGetBoundsWithOptions(self, []) }
    package var glyphPathBounds: CGRect { CTLineGetBoundsWithOptions(self, .useGlyphPathBounds) }
    package var imageBounds: CGRect { CTLineGetImageBounds(self, nil) }

    package func outlines(_ visit: (_ glyph: CGPath, _ position: CGPoint) -> Void) {
        for run in runs {
            guard let font = run.font else { continue }
            var glyphs = [CGGlyph](repeating: 0, count: run.glyphCount)
            var positions = [CGPoint](repeating: .zero, count: run.glyphCount)
            run.read(&glyphs, &positions)
            for (glyph, position) in zip(glyphs, positions) {
                if let path = CTFontCreatePathForGlyph(font, glyph, nil) { visit(path, position) }
            }
        }
    }

    package func clusters(in text: NSString) -> [LoomLineCluster] {
        var result: [LoomLineCluster] = []
        for run in runs {
            let glyphs = run.glyphs
            for cluster in LoomGlyphGroups(glyphs.map(\.index), in: text) {
                result.append(LoomLineCluster(location: cluster.location, extent: LoomLineExtent(of: glyphs[cluster.glyphs])))
            }
        }
        return result
    }
}

extension CTLine {
    package var glyphRuns: [CTRun] { runs }
}

extension CTFont {
    package var hasColorGlyphs: Bool { CTFontGetSymbolicTraits(self).contains(.traitColorGlyphs) }
    package var postScriptName: String { CTFontCopyPostScriptName(self) as String }

    package func bounds(of glyph: CGGlyph) -> CGRect {
        var glyph = glyph
        var bounds = CGRect.zero
        CTFontGetBoundingRectsForGlyphs(self, .default, &glyph, &bounds, 1)
        return bounds
    }
}

extension CTRun: LoomGlyphRun, LoomClusteredRun {
    fileprivate static let textStartKey = NSAttributedString.Key("LoomTextStart")
    private static let textStartName = textStartKey.rawValue as NSString
    fileprivate var textStart: Int {
        guard CTRunGetStringRange(self).location >= LoomTypesetter.Breaker.tailLead, let start = attributes.object(forKey: CTRun.textStartName) else { return 0 }
        return start as? Int ?? 0
    }

    package var characterRange: NSRange { characterRange(from: textStart) }
    package var stringIndices: [Int] { stringIndices(from: textStart) }

    fileprivate func characterRange(from start: Int) -> NSRange {
        let range = CTRunGetStringRange(self)
        return NSRange(location: range.location + start, length: range.length)
    }

    fileprivate func stringIndices(from start: Int) -> [Int] {
        var indices = [CFIndex](repeating: 0, count: glyphCount)
        CTRunGetStringIndices(self, CFRange(location: 0, length: 0), &indices)
        return start == 0 ? indices : indices.map { $0 + start }
    }

    package func imageBounds(of glyphs: Range<Int>, in context: CGContext) -> CGRect {
        CTRunGetImageBounds(self, context, CFRange(location: glyphs.lowerBound, length: glyphs.count))
    }

    package var glyphCount: Int { CTRunGetGlyphCount(self) }

    func extent(of glyphs: Range<Int>) -> LoomLineExtent? {
        guard !glyphs.isEmpty else { return nil }
        var origin = CGPoint.zero
        CTRunGetPositions(self, CFRange(location: glyphs.lowerBound, length: 1), &origin)
        let width = CGFloat(CTRunGetTypographicBounds(self, CFRange(location: glyphs.lowerBound, length: glyphs.count), nil, nil, nil))
        return LoomLineExtent(minX: origin.x, maxX: origin.x + width)
    }

    fileprivate func glyph(startingAt index: Int, from start: Int) -> Int? {
        let index = index - start, count = glyphCount, units = CTRunGetStringRange(self), offset = index - units.location
        guard offset > 0, offset < units.length, CTRunGetStatus(self).isEmpty, !isToken else { return nil }
        if offset < count {
            var prev: CFIndex = 0
            var cur: CFIndex = 0
            CTRunGetStringIndices(self, CFRange(location: offset - 1, length: 1), &prev)
            CTRunGetStringIndices(self, CFRange(location: offset, length: 1), &cur)
            if prev < index, cur == index { return offset }
        }
        return stringIndices(from: 0).firstIndex(of: index)
    }

    package func parts(of colors: [(range: NSRange, color: CGColor)]) -> [(run: CTRun, glyphs: Range<Int>, color: CGColor?)] {
        guard !colors.isEmpty, !isToken else { return glyphCount > 0 ? [(self, 0..<glyphCount, nil)] : [] }
        let textStart = textStart, units = characterRange(from: textStart)
        var parts: [(run: CTRun, glyphs: Range<Int>, color: CGColor?)] = []
        var start = 0
        for (range, color) in colors where range.location < NSMaxRange(units) && NSMaxRange(range) > units.location {
            let end = NSMaxRange(range) < NSMaxRange(units) ? glyph(startingAt: NSMaxRange(range), from: textStart) ?? start : glyphCount
            if start < end { parts.append((self, start..<end, color)) }
            start = end
        }
        return parts
    }

    package var isRightToLeft: Bool { CTRunGetStatus(self).contains(.rightToLeft) }
    package var isToken: Bool { attributes[CTLine.tokenKey.rawValue as NSString] != nil }
    package var attributes: NSDictionary { CTRunGetAttributes(self) as NSDictionary }
    package var imageBounds: CGRect { CTRunGetImageBounds(self, nil, CFRange(location: 0, length: 0)) }
    package var hasColorGlyphs: Bool { font?.hasColorGlyphs ?? false }

    package var font: CTFont? {
        guard let font = attributes[kCTFontAttributeName], CFGetTypeID(font as CFTypeRef) == CTFontGetTypeID() else { return nil }
        return (font as! CTFont)
    }

    package func read(_ glyphs: inout [CGGlyph], _ positions: inout [CGPoint]) {
        let all = CFRange(location: 0, length: 0)
        CTRunGetGlyphs(self, all, &glyphs)
        CTRunGetPositions(self, all, &positions)
    }

    package func ink(of parts: [Range<Int>]) -> CGRect {
        var glyphs = [CGGlyph](repeating: 0, count: glyphCount)
        var positions = [CGPoint](repeating: .zero, count: glyphCount)
        read(&glyphs, &positions)
        let font = font
        return parts.joined().reduce(.null) { ink, glyph in
            let bounds = font.map { $0.bounds(of: glyphs[glyph]).offsetBy(dx: positions[glyph].x, dy: positions[glyph].y) }
                ?? CTRunGetImageBounds(self, nil, CFRange(location: glyph, length: 1))
            return bounds.isEmpty ? ink : ink.union(bounds)
        }
    }

    package var drifts: Bool {
        var advances = [CGSize](repeating: .zero, count: glyphCount)
        guard !advances.isEmpty else { return false }
        CTRunGetAdvances(self, CFRange(location: 0, length: 0), &advances)
        return abs(advances.reduce(0) { $0 + $1.height }) > 0.001
    }

    package var glyphs: [LoomRunGlyph] {
        let count = CTRunGetGlyphCount(self)
        guard count > 0 else { return [] }
        let all = CFRange(location: 0, length: 0), indices = stringIndices
        var positions = [CGPoint](repeating: .zero, count: count)
        var advances = [CGSize](repeating: .zero, count: count)
        CTRunGetPositions(self, all, &positions)
        CTRunGetAdvances(self, all, &advances)
        return (0 ..< count).map { LoomRunGlyph(index: indices[$0], x: positions[$0].x, advance: advances[$0].width) }
    }

    package func draw(in context: CGContext, at baseline: CGPoint, glyphs: Range<Int>? = nil) {
        context.textPosition = baseline
        CTRunDraw(self, context, CFRange(location: glyphs?.lowerBound ?? 0, length: glyphs?.count ?? 0))
    }
}

struct GlyphCarets {
    private struct Glyph {
        var index = 0
        var pen: CGFloat = 0
        var advance: CGFloat = 0
    }

    private let text: NSString
    private let runs: [CTRun]
    private let start: Int
    private let end: Int
    private let textStart: Int

    init(_ line: CTLine, text: NSString) {
        let units = CTLineGetStringRange(line)
        textStart = line.textStart
        self.text = text
        runs = CTLineGetGlyphRuns(line) as! [CTRun]
        start = units.location
        end = units.location + units.length
    }

    func offsets(from first: Int, to second: Int, onlyLeftToRight: Bool = false) -> (start: CGFloat, end: CGFloat)? {
        let first = first - textStart, second = second - textStart
        guard start >= 0, first >= start, first < second, second <= end, end + textStart <= text.length else { return nil }
        if second < end, isBehindEllipsis(first) { return (0, 0) }
        var advances = [CGSize](repeating: .zero, count: end - start)
        var indices = [CFIndex](repeating: 0, count: end - start)
        var offsets: (start: CGFloat?, end: CGFloat?) = (nil, nil)
        var previousRun: CTRun?
        var previous = Glyph()
        var pen: CGFloat = 0
        var next = start
        for run in runs {
            let count = CTRunGetGlyphCount(run), glyphs = CFRange(location: 0, length: count)
            let units = CTRunGetStringRange(run), unitsEnd = units.location + units.length
            guard count > 0, count <= advances.count, units.location >= next else { return nil }
            let isForward = CTRunGetStatus(run).isEmpty
            guard isForward || !onlyLeftToRight else { return nil }
            if isForward { CTRunGetAdvances(run, glyphs, &advances) } else { CTRunGetBaseAdvancesAndOrigins(run, glyphs, &advances, nil) }
            guard advances[..<count].allSatisfy({ $0.width >= 0 }), isWidth(of: run, advances[..<count]) else { return nil }
            guard offsets.end == nil else {
                CTRunGetStringIndices(run, CFRange(location: 0, length: 1), &indices)
                guard !isForward || indices[0] == units.location else { return nil }
                continue
            }
            var origin = CGPoint.zero
            CTRunGetPositions(run, CFRange(location: 0, length: 1), &origin)
            guard isForward, abs(origin.x - pen) < 0.001 else { return nil }
            CTRunGetStringIndices(run, glyphs, &indices)
            for index in 0..<count {
                guard next < end, next < unitsEnd, indices[index] == next else { return nil }
                let glyph = Glyph(index: index, pen: pen, advance: advances[index].width)
                let following = index + 1 < count ? indices[index + 1] : unitsEnd
                if next == first || next == second {
                    guard following == next + 1, LoomGlyphCaretRules.isPlainEdge(in: text, at: next + textStart, start: start + textStart, end: end + textStart),
                          let offset = caret(after: previous, of: index == 0 ? previousRun : run, before: glyph, of: run) else { return nil }
                    if next == second {
                        offsets.end = offset
                        next = unitsEnd
                        break
                    }
                    offsets.start = offset
                }
                guard LoomGlyphCaretRules.isCharacter(in: text, from: next + textStart, to: following + textStart, startsRun: index == 0) else { return nil }
                previous = glyph
                next = following
                pen += glyph.advance
            }
            previousRun = run
        }
        if second == end, next == end, LoomGlyphCaretRules.endsWithSpaceAfterWord(in: text, start: start + textStart, end: end + textStart), let previousRun,
           let natural = natural(previous, of: previousRun), natural.kern == 0, natural.advance == previous.advance { offsets.end = pen }
        guard let start = offsets.start, let end = offsets.end else { return nil }
        return (start, end)
    }

    private func caret(after previous: Glyph, of previousRun: CTRun?, before glyph: Glyph, of run: CTRun) -> CGFloat? {
        guard let previousRun else { return glyph.pen }
        guard let before = natural(previous, of: previousRun) else { return nil }
        let after = before.kern != 0 && before.advance + before.kern == previous.advance && previous.advance - before.kern == before.advance && glyph.advance > 0
            ? natural(glyph, of: run)
            : nil
        return LoomGlyphCaretRules.kernedCaretOffset(
            previousPen: previous.pen,
            previousAdvance: previous.advance,
            beforeAdvance: before.advance,
            beforeKern: before.kern,
            glyphPen: glyph.pen,
            glyphAdvance: glyph.advance,
            afterAdvance: after?.advance,
            afterKern: after?.kern,
            centersInKerning: GlyphCarets.centersCaretsInKerning
        )
    }

    private func natural(_ glyph: Glyph, of run: CTRun) -> (advance: CGFloat, kern: CGFloat)? {
        let attributes = CTRunGetAttributes(run) as NSDictionary
        guard attributes[GlyphCarets.trackingName] == nil,
              let font = attributes[GlyphCarets.fontName] as AnyObject?, CFGetTypeID(font) == CTFontGetTypeID() else { return nil }
        let kern = attributes[GlyphCarets.kernName] as? CGFloat ?? 0
        guard kern == 0 || attributes[GlyphCarets.delegateName] == nil else { return nil }
        var name: CGGlyph = 0
        var advance = CGSize.zero
        CTRunGetGlyphs(run, CFRange(location: glyph.index, length: 1), &name)
        CTFontGetAdvancesForGlyphs(font as! CTFont, .horizontal, &name, &advance, 1)
        return (advance.width, kern)
    }

    private func isWidth(of run: CTRun, _ advances: ArraySlice<CGSize>) -> Bool {
        let width = CGFloat(CTRunGetTypographicBounds(run, CFRange(location: 0, length: 0), nil, nil, nil))
        return abs(advances.reduce(0) { $0 + $1.width } - width) < 0.001
    }

    private func isBehindEllipsis(_ index: Int) -> Bool {
        guard let ellipsis = runs.last else { return false }
        let hidden = CTRunGetStringRange(ellipsis)
        return index > hidden.location && hidden.location + hidden.length >= end && CTRunGetGlyphCount(ellipsis) == 1 && CTRunGetStatus(ellipsis).isEmpty
            && (CTRunGetAttributes(ellipsis) as NSDictionary)[GlyphCarets.ellipsisName] != nil
            && runs.dropLast().allSatisfy { CTRunGetStringRange($0).location + CTRunGetStringRange($0).length <= hidden.location }
    }

    private static let ellipsisName = CTLine.tokenKey.rawValue as NSString
    private static let fontName = kCTFontAttributeName as NSString
    private static let trackingName = kCTTrackingAttributeName as NSString
    private static let delegateName = kCTRunDelegateAttributeName as NSString
    private static let kernName = kCTKernAttributeName as NSString

    private static let centersCaretsInKerning: Bool = {
        let font = LoomFont.systemFont(ofSize: 16)
        let plain = LoomTypesetter.line("oo", font: font), kerned = LoomTypesetter.line("oo", font: font, kern: 8)
        return CTLineGetOffsetForStringIndex(kerned, 1, nil) == CTLineGetOffsetForStringIndex(plain, 1, nil) + 4
    }()
}
#endif
