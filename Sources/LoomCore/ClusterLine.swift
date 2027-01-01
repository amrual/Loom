import CLoomBridge
import Foundation
import LoomBridge
import LoomGeometry

public struct LoomGlyphCluster: Equatable {
    public let range: NSRange
    public let advance: CGFloat
    public let hasColor: Bool

    public init(range: NSRange, advance: CGFloat, hasColor: Bool = false) {
        self.range = range
        self.advance = advance
        self.hasColor = hasColor
    }
}

public typealias LoomReadingPart = LoomBidiPart

public protocol LoomTextShaper: AnyObject {
    func clusters(of text: String, style: LoomClusterStyle) -> [LoomGlyphCluster]
    func readingParts(of text: String) -> [LoomReadingPart]
    func mask(of text: String, font: LoomFont, scale: CGFloat, x: CGFloat) -> LoomTextMask?
    func face(of font: LoomFont) -> LoomShapedFace?
}

public struct LoomShapedFace {
    public let family: String
    public let size: Double
    public let weight: Double
    public let flags: UInt32
    public let features: String

    public init(family: String, size: Double, weight: Double, flags: UInt32, features: String) {
        (self.family, self.size, self.weight, self.flags, self.features) = (family, size, weight, flags, features)
    }
}

public struct LoomTextMask {
    public let x: Int
    public let y: Int
    public let width: Int
    public let height: Int
    public let bytes: [UInt8]

    public init(x: Int, y: Int, width: Int, height: Int, bytes: [UInt8]) {
        (self.x, self.y, self.width, self.height, self.bytes) = (x, y, width, height, bytes)
    }
}

extension LoomTextShaper {
    public func readingParts(of text: String) -> [LoomReadingPart] { [] }
    public func mask(of text: String, font: LoomFont, scale: CGFloat, x: CGFloat) -> LoomTextMask? { nil }
    public func face(of font: LoomFont) -> LoomShapedFace? { nil }
}

public struct LoomClusterStyle {
    public var font: LoomFont
    public var color: LoomColor?
    public var kern: CGFloat
    public var strikethrough: Bool
    public var underline: Bool
    public var face = 0
    package var isToken = false
    public var attachment: CGFloat?
    public var gap: CGFloat = 0

    public init(font: LoomFont, color: LoomColor? = nil, kern: CGFloat = 0, strikethrough: Bool = false, underline: Bool = false) {
        self.font = font
        self.color = color
        self.kern = kern
        self.strikethrough = strikethrough
        self.underline = underline
    }

    func shapes(like other: Self) -> Bool {
        font === other.font && kern == other.kern && face == other.face && attachment == nil && other.attachment == nil
    }
}

public final class LoomClusterLine: LoomLineGeometry {
    public struct Glyphs {
        public let range: NSRange
        public let x: CGFloat
        public let advance: CGFloat
        public let isRightToLeft: Bool
        public let isToken: Bool
        public let hasColor: Bool
        public let style: LoomClusterStyle
        fileprivate let logical: Int
    }

    public let characterRange: NSRange
    public let metrics: LoomLineMetrics
    public let glyphs: [Glyphs]
    public let cut: Range<Int>?
    public let containsRightToLeft: Bool
    public let startsRightToLeft: Bool
    private let row: LoomLabelRow
    private let directions: [LoomLabelRun]
    fileprivate let styles: [LoomClusterStyle]
    fileprivate let breaker: LoomClusterBreaker

    fileprivate init(_ row: LoomLabelRow, placed: ArraySlice<LoomPlacedGlyph>, runs: [LoomLabelRun], styles: [LoomClusterStyle], breaker: LoomClusterBreaker) {
        (self.row, directions, self.styles, self.breaker) = (row, runs, styles, breaker)
        characterRange = NSRange(location: row.location, length: row.length)
        metrics = row.metrics
        cut = row.cut
        containsRightToLeft = row.containsRTL
        startsRightToLeft = row.startsRTL
        glyphs = placed.map {
            Glyphs(range: NSRange(location: $0.location, length: $0.length), x: $0.x, advance: $0.advance, isRightToLeft: $0.isRightToLeft,
                   isToken: $0.isToken, hasColor: $0.hasColor, style: styles[$0.style], logical: $0.logical)
        }
    }

    public var typographicBounds: LoomLineMetrics { metrics }
    public var mixesDirections: Bool { containsRightToLeft && glyphs.contains { !$0.isRightToLeft } }
    public var glyphCount: Int { glyphs.count }

    public var directionRuns: [LoomLineRun] {
        directions.map {
            LoomLineRun(range: NSRange(location: $0.location, length: $0.length), extent: LoomLineExtent(minX: $0.min, maxX: $0.max),
                        isRightToLeft: $0.isRightToLeft, isToken: $0.isToken)
        }
    }

    public var contextColorStart: Int? { glyphs.first { $0.style.color == nil }?.range.location }

    package typealias Spot = (start: LoomLineCaret, end: LoomLineCaret, ink: LoomLineExtent?)

    private func spot(_ range: NSRange, ink: Bool) -> Spot {
        let start = caret(at: range.location)
        let end = range.length == 0 ? start : caret(at: NSMaxRange(range))
        return (start, end, ink ? glyphExtent(of: range) : nil)
    }

    public func caret(at index: Int) -> LoomLineCaret {
        func glyph(_ i: Int) -> Glyphs? {
            guard i >= 0, i < row.logical, i < glyphs.count else { return nil }
            let visual = glyphs[i].logical
            return visual >= 0 && visual < glyphs.count ? glyphs[visual] : nil
        }
        func leading(_ g: Glyphs) -> CGFloat { g.isRightToLeft ? g.x + g.advance : g.x }
        func trailing(_ g: Glyphs) -> CGFloat { g.isRightToLeft ? g.x : g.x + g.advance }
        guard let first = glyph(0), let last = glyph(row.logical - 1) else { return LoomLineCaret(primary: 0, secondary: 0) }
        let location = characterRange.location
        if index <= location {
            let edge = first.range.location == location ? leading(first) : 0
            return LoomLineCaret(primary: edge, secondary: edge)
        }
        let end = location + characterRange.length
        let lastEnd = NSMaxRange(last.range)
        if index >= lastEnd {
            let edge = index == lastEnd || (index >= end && lastEnd == end) ? trailing(last) : 0
            return LoomLineCaret(primary: edge, secondary: edge)
        }
        let low = (0..<row.logical).prefixEnd { position in
            guard let item = glyph(position) else { return false }
            return NSMaxRange(item.range) <= index
        }
        guard let current = glyph(low), current.range.location <= index else { return LoomLineCaret(primary: 0, secondary: 0) }
        let before = current.range.location == index ? glyph(low - 1) : nil
        let lead = leading(current)
        return LoomLineCaret(primary: lead, secondary: before.map(trailing) ?? lead)
    }

    public func character(at point: CGPoint) -> Int { hit(at: point.x).character }

    package func glyphIndex(at x: CGFloat) -> Int? { hit(at: x).glyph }

    package func hit(at x: CGFloat) -> (character: Int, glyph: Int?) {
        let after = glyphs.first { !$0.isToken && x < $0.x + $0.advance }
        guard let nearest = after ?? glyphs.last(where: { !$0.isToken }) else { return (characterRange.location, nil) }
        let character = (x >= nearest.x + nearest.advance / 2) != nearest.isRightToLeft ? NSMaxRange(nearest.range) : nearest.range.location
        let under = after.flatMap { first in
            x >= first.x ? first : glyphs.first { !$0.isToken && x >= $0.x && x < $0.x + $0.advance }
        }
        return (character, under?.range.location)
    }

    public func pen(flush: CGFloat, width: CGFloat) -> CGFloat {
        max(0, (width - metrics.inkWidth) * flush)
    }

    public func glyphExtent(of range: NSRange) -> LoomLineExtent? {
        var found: LoomLineExtent?
        for glyph in glyphs where !glyph.isToken && NSLocationInRange(glyph.range.location, range) {
            let part = LoomLineExtent(minX: glyph.x, maxX: glyph.x + glyph.advance)
            found = found?.union(part) ?? part
        }
        return found
    }

    package static func spots(_ asks: [(line: LoomClusterLine, range: NSRange, ink: Bool)]) -> LazyMapSequence<[(line: LoomClusterLine, range: NSRange, ink: Bool)], Spot> {
        asks.lazy.map { $0.line.spot($0.range, ink: $0.ink) }
    }

    package static func inked(_ asks: [(line: LoomClusterLine, ranges: [NSRange])]) -> [Spot] {
        asks.flatMap { line, ranges in ranges.map { line.spot($0, ink: true) } }
    }

    func fitted(in width: CGFloat, truncation: LoomTextTruncation, token: () -> LoomClusterLine,
                unfitted: (LoomClusterLine) -> LoomClusterLine?) -> LoomClusterLine? {
        guard metrics.inkWidth > width else { return self }
        let mark = token()
        return mark.metrics.width > width ? unfitted(mark) : cut(to: width, truncation: truncation, mark: mark)
    }

    func cut(to width: CGFloat, truncation: LoomTextTruncation, mark: LoomClusterLine) -> LoomClusterLine {
        var ask = LoomLabelAsk()
        (ask.start, ask.length, ask.width, ask.truncation) = (characterRange.location, characterRange.length, Double(width), truncation.rawValue)
        let laid = breaker.lay(ask, rows: 1, places: characterRange.length + mark.characterRange.length, initialMark: mark)
        return laid?.lines.first ?? self
    }
}

private extension LoomLabelRow {
    var metrics: LoomLineMetrics {
        LoomLineMetrics(width: CGFloat(width), trailingWhitespace: CGFloat(trailing), ascent: CGFloat(ascent), descent: CGFloat(descent), leading: CGFloat(leading))
    }

    var cut: Range<Int>? { isCut ? cutStart..<cutEnd : nil }
}

public final class LoomClusterBreaker {
    private let object: LoomBridgeObject?
    private let text: LoomClusterText
    let source: NSString
    public let length: Int

    fileprivate init(_ text: LoomClusterText, parts: [LoomReadingPart]) {
        let source = text.string as NSString
        self.source = source
        self.text = text
        length = source.length
        var units = [unichar](repeating: 0, count: length)
        source.getCharacters(&units, range: NSRange(location: 0, length: length))
        let letters = text.letters(in: NSRange(location: 0, length: length), source: source)
        let spans = text.spans, looks = text.looks
        object = try? LoomBridgeObject(loom_label_open(units, units.count, letters, letters.count, spans, spans.count, looks, looks.count, parts, parts.count))
    }

    fileprivate func call<R>(_ body: (UInt64) -> R) -> R { object?.use(body) ?? body(0) }

    fileprivate var id: UInt64 { object?.id ?? 0 }

    public func suggestedCount(at start: Int, width: CGFloat) -> Int {
        var ask = LoomLabelAsk()
        (ask.start, ask.length, ask.width) = (start, -1, Double(width))
        ask.stack = LoomLabelStack(limit: 1, mode: LoomTextLineMode.compact.rawValue)
        (ask.truncation, ask.cutsOnlyWhenTextRemains, ask.keepsWidestLine) = (4, true, true)
        return lay(ask, rows: 1, places: 0)?.rows.first?.length ?? 0
    }

    public func clusterEnd(at start: Int, width: CGFloat) -> Int {
        var ask = LoomLabelAsk()
        (ask.start, ask.length, ask.width) = (start, -1, Double(width))
        (ask.cutsOnlyWhenTextRemains, ask.breaksClusters) = (true, true)
        return start + max(0, (lay(ask, rows: 1, places: 0)?.rows.first?.length ?? 0) - 1)
    }

    public func line(at start: Int, count: Int) -> LoomClusterLine {
        var ask = LoomLabelAsk()
        (ask.start, ask.length) = (start, max(0, count))
        let places = max(1, min(ask.length, max(0, length - start)))
        return lay(ask, rows: 1, places: places)?.lines.first ?? LoomClusterLine(LoomLabelRow(), placed: [], runs: [], styles: text.styles, breaker: self)
    }

    package struct Laid {
        package let answer: LoomLabelLay
        package let rows: ArraySlice<LoomLabelRow>
        package let lines: [LoomClusterLine]
        package let source: LoomClusterLine?
        package let boxes: [LoomBlockBackdrop]
    }

    package func lay(_ ask: LoomLabelAsk, options: [LoomBlockOptions] = [], blocks: [LoomLayoutBlock] = [],
                     rows rowCount: Int, places: Int, initialMark: LoomClusterLine? = nil, keeping previous: Laid? = nil,
                     mark: (_ at: Int, _ styled: Bool) -> LoomClusterLine? = { _, _ in nil }) -> Laid? {
        var rows = [LoomLabelRow](repeating: LoomLabelRow(), count: ask.above + rowCount)
        if let previous { rows.replaceSubrange(0..<ask.above, with: previous.rows.prefix(ask.above)) }
        var placed = [LoomPlacedGlyph](repeating: LoomPlacedGlyph(), count: places)
        var runs = [LoomLabelRun](repeating: LoomLabelRun(), count: places)
        var boxes = [LoomBlockBackdrop](repeating: LoomBlockBackdrop(), count: blocks.count)
        var wanted = NSRange(), letters: [LoomLabelLetter] = []
        var marked = initialMark
        var answer = LoomLabelLay()
        while true {
            let held = LoomLabelMark(id: marked?.breaker.id ?? 0, start: marked?.characterRange.location ?? 0, length: marked?.characterRange.length ?? 0)
            answer = call { loom_label_lay($0, ask, held, options, options.count, blocks, blocks.count, wanted.location, wanted.length, letters, letters.count,
                                           &rows, rows.count, &placed, placed.count, &runs, runs.count, &boxes, boxes.count) }
            let next = NSRange(location: answer.wantedStart, length: answer.wantedLength)
            if next.length > 0, next != wanted {
                wanted = next
                letters = text.letters(in: next, source: source)
            } else if answer.wantsMark, marked == nil, let created = mark(answer.markAt, answer.markStyled) {
                marked = created
            } else if answer.isShort {
                if rows.count < ask.above + answer.lines {
                    rows.append(contentsOf: repeatElement(LoomLabelRow(), count: ask.above + answer.lines - rows.count))
                }
                if places > 0 || marked != nil {
                    placed = [LoomPlacedGlyph](repeating: LoomPlacedGlyph(), count: answer.glyphs)
                    runs = [LoomLabelRun](repeating: LoomLabelRun(), count: answer.runs)
                }
                boxes = [LoomBlockBackdrop](repeating: LoomBlockBackdrop(), count: answer.boxes)
            } else {
                break
            }
        }
        guard answer.laid else { return nil }
        let styles = marked.map { text.styles + $0.styles } ?? text.styles
        var glyph = 0, run = 0
        let found = rows.prefix(ask.above + answer.lines)
        let drawn = places == 0 && marked == nil ? found.prefix(0) : found
        var allLines = drawn.dropFirst(ask.above).map { row -> LoomClusterLine in
            defer { (glyph, run) = (glyph + row.glyphs, run + row.runs) }
            if row.isMark, let marked { return marked }
            let glyphs = row.glyphs > 0 && glyph + row.glyphs <= placed.count ? placed[glyph..<glyph + row.glyphs] : []
            let lineRuns = row.runs > 0 && run + row.runs <= runs.count ? Array(runs[run..<run + row.runs]) : []
            return LoomClusterLine(row, placed: glyphs, runs: lineRuns, styles: styles, breaker: self)
        }
        let sourceLine = answer.hasSource && !allLines.isEmpty ? allLines.removeLast() : nil
        if let previous { allLines.insert(contentsOf: previous.lines.prefix(ask.above), at: 0) }
        let shownRows = answer.hasSource ? found.dropLast() : found
        return Laid(answer: answer, rows: shownRows, lines: allLines, source: sourceLine,
                    boxes: Array(boxes.prefix(answer.boxes)))
    }

    public func rest(at start: Int) -> LoomClusterLine { line(at: start, count: length - start) }

    public func count(at start: Int, width: CGFloat) -> Int {
        let count = suggestedCount(at: start, width: width)
        return count > 0 ? count : clusterEnd(at: start, width: width) - start + 1
    }
}

public struct LoomClusterText {
    public struct Run {
        public let text: String
        public let style: LoomClusterStyle

        public init(_ text: String, style: LoomClusterStyle) {
            self.text = text
            self.style = style
        }
    }

    public private(set) var string = ""
    public private(set) var length = 0
    fileprivate var styles: [LoomClusterStyle] = []
    private var runs: [(range: NSRange, text: String)] = []
    private let shaper: LoomTextShaper

    package init(shaper: LoomTextShaper) {
        self.shaper = shaper
    }

    public init(_ runs: [Run], shaper: LoomTextShaper) {
        self.init(shaper: shaper)
        for run in runs { append(run.text, style: run.style) }
    }

    package mutating func append(_ text: String, style: LoomClusterStyle) {
        guard !text.isEmpty else { return }
        let range = NSRange(location: length, length: text.utf16.count)
        runs.append((range, text))
        styles.append(style)
        if length == 0 { string = text } else { string.append(text) }
        length += range.length
    }

    public var firstFont: LoomFont? { styles.first?.font }

    public func breaker() -> LoomClusterBreaker {
        LoomClusterBreaker(self, parts: shaper.readingParts(of: string))
    }

    fileprivate var spans: [LoomLabelSpan] {
        runs.indices.map { LoomLabelSpan(end: NSMaxRange(runs[$0].range), style: $0) }
    }

    fileprivate var looks: [LoomLabelLook] {
        var alike = 0
        return styles.enumerated().map { index, style in
            if index > 0, !style.shapes(like: styles[index - 1]) { alike = index }
            return LoomLabelLook(ascent: Double(style.font.ascender), descent: Double(-style.font.descender), leading: Double(style.font.leading),
                                 gap: Double(style.gap), alike: alike, attached: style.attachment != nil, token: style.isToken)
        }
    }

    private func text(of runs: ClosedRange<Int>, in range: NSRange, source: NSString) -> String {
        guard range.location == self.runs[runs.lowerBound].range.location, NSMaxRange(range) == NSMaxRange(self.runs[runs.upperBound].range) else {
            return source.substring(with: range)
        }
        return runs.count == 1 ? self.runs[runs.lowerBound].text : self.runs[runs].map(\.text).joined()
    }

    fileprivate func letters(in selection: NSRange, source: NSString) -> [LoomLabelLetter] {
        var letters: [LoomLabelLetter] = []
        letters.reserveCapacity(selection.length)
        var first = selection.location == 0 ? 0 : runs.prefixEnd { NSMaxRange($0.range) <= selection.location }
        while first < runs.count, runs[first].range.location < NSMaxRange(selection) {
            let style = styles[first]
            var last = first
            if let width = style.attachment {
                let range = NSIntersectionRange(selection, runs[first].range)
                letters.append(LoomLabelLetter(location: range.location, length: range.length, advance: Double(width), hasColor: false))
                first += 1
                continue
            }
            while last + 1 < runs.count, runs[last + 1].range.location < NSMaxRange(selection), styles[last + 1].shapes(like: style) { last += 1 }
            let range = NSIntersectionRange(selection, NSUnionRange(runs[first].range, runs[last].range))
            let part = range.length == length ? string : text(of: first...last, in: range, source: source)
            for cluster in shaper.clusters(of: part, style: style) {
                letters.append(LoomLabelLetter(location: range.location + cluster.range.location, length: cluster.range.length,
                                               advance: Double(cluster.advance), hasColor: cluster.hasColor))
            }
            first = last + 1
        }
        return letters
    }

    public func mark(_ text: String, font: LoomFont, color: LoomColor) -> LoomClusterLine {
        mark(text, style: LoomClusterStyle(font: font, color: color))
    }

    func mark(_ text: String, style: LoomClusterStyle) -> LoomClusterLine {
        LoomClusterText([Run(text, style: style)], shaper: shaper).breaker().rest(at: 0)
    }

    public func style(at location: Int, effectiveRange: inout NSRange) -> LoomClusterStyle? {
        guard location >= 0, location < length else { return nil }
        let run = runs.prefixEnd { NSMaxRange($0.range) <= location }
        effectiveRange = runs[run].range
        return styles[run]
    }

    public func forEachStyle(in range: NSRange, _ body: (NSRange, LoomClusterStyle) -> Void) {
        for (run, style) in zip(runs, styles) {
            let part = NSIntersectionRange(run.range, range)
            if part.length > 0 { body(part, style) }
        }
    }
}

#if !(canImport(AppKit) && canImport(CoreText))
public typealias LoomShapedLine = LoomClusterLine
public typealias LoomLineTruncation = LoomTextTruncation

extension LoomClusterText: LoomParagraphText {
    public func ellipsis(font: LoomFont, color: LoomColor) -> LoomClusterLine { mark("…", font: font, color: color) }

    public func layParagraph(ask: LoomLabelAsk, options: LoomBlockOptions, blocks: [LoomLayoutBlock],
                             mark: (_ at: Int) -> LoomClusterLine) -> LoomParagraphFlow? {
        let rowCount = options.limit > 0 ? options.limit : max(1, min(length, 64))
        guard let laid = breaker().lay(ask, options: [options], blocks: blocks, rows: rowCount, places: length + 8,
                                       mark: { at, _ in mark(at) }) else { return nil }
        let rows = zip(laid.lines, laid.rows).map { line, row in
            LoomParagraphFlow.Row(line: line, location: row.location, length: row.length, x: CGFloat(row.x), y: CGFloat(row.y), boxed: row.boxed)
        }
        return LoomParagraphFlow(rows: rows, boxes: laid.boxes, width: CGFloat(laid.answer.width), height: CGFloat(laid.answer.height),
                                 boxWidth: CGFloat(laid.answer.boxWidth), truncated: laid.answer.truncated)
    }

    public func forEachDecorationRun(in range: NSRange, _ body: (NSRange, LoomDecorationRun) -> Void) {
        forEachStyle(in: range) { range, style in
            body(range, LoomDecorationRun(font: style.font, color: style.color, strikethrough: style.strikethrough, underline: style.underline))
        }
    }
}
#endif
