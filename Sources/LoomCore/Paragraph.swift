import CLoomBridge
import Foundation
import LoomGeometry

public struct LoomParagraphOptions {
    public enum Rules {
        case paragraph
        case textView
    }

    public struct Cutouts {
        public var topLeading: CGSize?
        public var topTrailing: CGSize?
        public var bottomTrailing: CGSize?

        public init(topLeading: CGSize? = nil, topTrailing: CGSize? = nil, bottomTrailing: CGSize? = nil) {
            self.topLeading = topLeading
            self.topTrailing = topTrailing
            self.bottomTrailing = bottomTrailing
        }
    }

    public var rules = Rules.paragraph
    public var lineLimit: Int?
    public var lineSpacing: CGFloat?
    public var defaultFont: LoomFont?
    public var cutouts = Cutouts()
    public var truncation = LoomLineTruncation.end
    public var truncationColor: LoomColor?
    public var penFlush: CGFloat = 0
    public var baselineOffset: CGFloat = 0
    public var glyphOffset: CGFloat = 0
    public var rightToLeftBlockInset: CGFloat = 28
    public var fillsWidth = false
    public var embeddedPixelScale: CGFloat?

    public init() {}
}

public typealias LoomParagraphBlock = LoomLayoutBlock

extension LoomLayoutBlock {
    public init(range: NSRange, padding: CGFloat, trailingInset: CGFloat, headerSize: CGSize = CGSize(width: 0, height: 0), id: Int = 0) {
        self.init(start: range.location, length: range.length, id: id, padding: padding, trailing: trailingInset,
                  header: headerSize.height, headerWidth: headerSize.width, measured: true)
    }
}

public struct LoomParagraphShape {
    public struct Line {
        public let line: LoomShapedLine
        public let range: NSRange
        public let frame: CGRect
        public let flush: CGFloat
        public let isLastAllowedLine: Bool
        public let isRightToLeft: Bool
        public let startsInBlock: Bool
    }
    public struct Block {
        public let index: Int
        public let firstLine: NSRange
        public var frame: CGRect
    }
    public struct EmbeddedItem {
        public let index: Int
        public let line: Int
        public let range: NSRange
        public let rect: CGRect
    }
    public struct Decoration {
        public enum Kind {
            case strikethrough
            case underline
        }

        public let kind: Kind
        public let line: Int
        public let range: NSRange
        public let color: LoomColor?
        public let frame: CGRect
    }

    public internal(set) var lines: [Line] = []
    public internal(set) var blocks: [Block] = []
    public internal(set) var size = CGSize.zero
    public internal(set) var lineHeight: CGFloat = 0
    public internal(set) var truncated = false
    public internal(set) var embeddedItems: [EmbeddedItem] = []
    public internal(set) var decorations: [Decoration] = []
    let options: LoomParagraphOptions
}

public struct LoomParagraph {
    let label: LoomParagraphText
    let shaped: LoomParagraphText
    let blocks: [LoomParagraphBlock]
    let embeddedRanges: [NSRange]
    let underlineRanges: [NSRange]
    let undecoratedRanges: [NSRange]
    let hasDecorations: Bool

    public init(_ label: LoomParagraphText, shaped: LoomParagraphText, blocks: [LoomParagraphBlock] = [], embeddedRanges: [NSRange] = [],
                underlineRanges: [NSRange] = [], undecoratedRanges: [NSRange] = [], hasDecorations: Bool = false) {
        self.label = label
        self.shaped = shaped
        self.blocks = blocks
        self.embeddedRanges = embeddedRanges
        self.underlineRanges = underlineRanges
        self.undecoratedRanges = undecoratedRanges
        self.hasDecorations = hasDecorations
    }

    public func shape(width: CGFloat, options: LoomParagraphOptions = .init()) -> LoomParagraphShape {
        var result = LoomParagraphShape(options: options)
        if options.fillsWidth { result.size.width = max(0, width) }
        guard label.length > 0, width.isFinite || options.rules == .textView, let font = label.firstFont ?? options.defaultFont else { return result }
        let height = LoomTextBaseline.lineHeight(font), spacing = options.lineSpacing ?? LoomTextBaseline.spacing(lineHeight: height)
        let cut = options.cutouts.topLeading ?? options.cutouts.topTrailing, limit = options.lineLimit ?? 0
        let config = LoomBlockOptions(length: label.length, limit: limit, width: width, lineHeight: height, spacing: spacing,
                                      lift: LoomTextBaseline.lift(font, lineHeight: height, spacing: spacing), offset: options.baselineOffset,
                                      cutWidth: Double(cut?.width ?? 0), cutHeight: Double(cut?.height ?? 0),
                                      leadingCut: options.cutouts.topLeading != nil, hasCut: cut != nil, quote: false,
                                      clips: false, textView: options.rules == .textView)
        var ask = LoomLabelAsk()
        (ask.length, ask.width, ask.reserve) = (-1, Double(width), Double(options.cutouts.bottomTrailing?.width ?? 0))
        ask.truncation = options.truncation == .middle ? 1 : options.truncation == .start ? 2 : 0
        result.lineHeight = height
        guard let laid = shaped.layParagraph(ask: ask, options: config, blocks: blocks, mark: { at in
            label.ellipsis(font: font, color: options.truncationColor ?? visibleColor(near: at))
        }) else { return result }
        result.truncated = laid.truncated
        result.lines = laid.rows.enumerated().map { index, row in
            let line = row.line, isLast = limit > 0 && index == limit - 1
            let range = isLast ? NSIntersectionRange(line.characterRange, NSRange(location: 0, length: label.length)) : NSRange(location: row.location, length: row.length)
            let rtl = LoomTextDirection.isRightToLeftLine(index, lineLimit: options.lineLimit, starts: line.startsRightToLeft, contains: line.containsRightToLeft)
            return .init(line: line, range: range, frame: CGRect(x: row.x, y: row.y, width: ceil(line.metrics.inkWidth), height: height),
                         flush: rtl && (options.penFlush == 0 || options.penFlush == 1) ? 1 - options.penFlush : options.penFlush,
                         isLastAllowedLine: isLast, isRightToLeft: rtl, startsInBlock: row.boxed)
        }
        result.size = CGSize(width: laid.width, height: laid.height)
        result.blocks = laid.boxes.map {
            .init(index: $0.index, firstLine: NSRange(location: $0.start, length: $0.length), frame: CGRect(x: 0, y: $0.y, width: laid.boxWidth, height: $0.height))
        }
        for (index, row) in laid.rows.enumerated() where hasDecorations {
            if laid.truncated, let plain = row.line.contextColorStart, plain <= row.location { continue }
            decorate(&result, line: index, font: font)
        }
        if options.fillsWidth { result.size.width = max(result.size.width, width) }
        return result
    }

    private func decorate(_ shape: inout LoomParagraphShape, line index: Int, font: LoomFont) {
        let line = shape.lines[index]
        label.forEachDecorationRun(in: line.range) { range, run in
            let start = NSRange(location: range.location, length: 1), items = embeddedRanges.touching(range)
            let spots = items.isEmpty ? [] : LoomShapedLine.inked([(line.line, items.map { NSIntersectionRange($0, range) })])
            for (item, spot) in zip(items.indices, spots) {
                let part = NSIntersectionRange(items[item], range)
                guard let found = line.line.mediaFrame(of: part, at: spot, metrics: line.line.metrics) else { continue }
                let rect = found.offsetBy(dx: line.frame.minX, dy: line.frame.minY)
                    .offsetBy(dx: floor(line.line.pen(flush: line.flush, width: shape.size.width)), dy: 0)
                shape.embeddedItems.append(.init(index: item, line: index, range: part, rect: rect.floored(to: shape.options.embeddedPixelScale)))
            }
            guard line.isLastAllowedLine || undecoratedRanges.touching(start).isEmpty else { return }
            let strikes = run.strikethrough && items.isEmpty, underlines = run.underline || !underlineRanges.touching(start).isEmpty
            guard strikes || underlines, let span = line.ruleSpan(range) else { return }
            func rule(_ kind: LoomParagraphShape.Decoration.Kind, height: CGFloat) {
                let frame = CGRect(x: span.lowerBound, y: 0, width: span.upperBound - span.lowerBound, height: height)
                shape.decorations.append(.init(kind: kind, line: index, range: range, color: run.color, frame: frame))
            }
            if strikes { rule(.strikethrough, height: LoomTextBaseline.capHeight(run.font ?? font)) }
            if underlines { rule(.underline, height: line.frame.height) }
        }
    }

    private func visibleColor(near index: Int) -> LoomColor {
        var before: LoomColor?, after: LoomColor?
        for part in [NSRange(location: index, length: 1), NSRange(location: 0, length: label.length)] where before == nil {
            label.forEachDecorationRun(in: part) { range, run in
                let color = run.color ?? .fallbackInk
                guard color.alpha > 0 else { return }
                if range.location <= index { before = color } else { after = after ?? color }
            }
        }
        return before ?? after ?? .fallbackInk
    }
}

private extension LoomParagraphShape.Line {
    func ruleSpan(_ range: NSRange) -> ClosedRange<CGFloat>? {
        let start = floor(line.caret(at: range.location).primary)
        var end = ceil(line.caret(at: NSMaxRange(range)).primary)
        if isLastAllowedLine {
            if start > 0, end == 0, line.glyphExtent(of: range).map({ $0.minX + $0.maxX >= start * 2 }) ?? true { end = frame.width }
            if start == 0, !NSLocationInRange(line.character(at: CGPoint(x: 0, y: frame.minY)), range) { return nil }
        }
        return min(start, end)...max(start, end)
    }
}

private extension [NSRange] {
    func touching(_ range: NSRange) -> ArraySlice<NSRange> {
        self[prefixEnd { NSMaxRange($0) <= range.location }...].prefix { $0.location < NSMaxRange(range) }
    }
}

private extension CGRect {
    func floored(to scale: CGFloat?) -> CGRect {
        guard let scale else { return self }
        return CGRect(x: floor(minX * scale) / scale, y: floor(minY * scale) / scale, width: floor(width * scale) / scale, height: floor(height * scale) / scale)
    }
}

extension LoomParagraphShape {
    public func glyphOrigins(drawingSize: CGSize? = nil) -> [CGPoint] {
        let drawing = drawingSize ?? size
        let top = round((drawing.height - size.height) / 2)
        return lines.map { line in
            var pen = line.line.pen(flush: line.flush, width: drawing.width)
            if line.flush == 1, let cutout = options.cutouts.topTrailing, line.frame.maxY <= cutout.height { pen -= cutout.width }
            if line.isRightToLeft, blocks.contains(where: { $0.frame.contains(line.frame.origin) }) { pen -= options.rightToLeftBlockInset }
            return CGPoint(x: pen + line.frame.minX, y: top + line.frame.minY + options.glyphOffset)
        }
    }

    public func textRects(for range: NSRange) -> [(line: Int, rect: CGRect)] {
        rects(for: [range], ink: false) { _, _, spot in
            let start = spot.start, end = spot.end
            guard start.primary == end.primary else { return [min(start.primary, end.primary)...max(start.primary, end.primary)] }
            return [min(start.primary, start.secondary, end.secondary)...max(start.primary, start.secondary, end.secondary)]
        } origin: { lines[$0].frame.minX }[0]
    }

    public func coverRects(for range: NSRange) -> [(line: Int, rect: CGRect)] { coverRects(for: [range])[0] }

    public func coverRects(for ranges: [NSRange]) -> [[(line: Int, rect: CGRect)]] {
        let origins = glyphOrigins()
        return rects(for: ranges, ink: true) { line, part, spot in
            let spans = line.line.visualSpans(part, skipsTokens: true, at: spot), left = spans[0].lowerBound, right = spans[spans.count - 1].upperBound
            guard let ink = spot.ink, ink.minX < left - 0.5 || ink.maxX > right + 0.5 else { return spans }
            return [min(left, ink.minX)...max(right, ink.maxX)]
        } origin: { origins[$0].x }
    }

    private func rects(for ranges: [NSRange], ink: Bool, spans: (Line, NSRange, LoomShapedLine.Spot) -> [ClosedRange<CGFloat>], origin: (Int) -> CGFloat) -> [[(line: Int, rect: CGRect)]] {
        var parts: [(at: Int, index: Int)] = [], asks: [(line: LoomShapedLine, range: NSRange, ink: Bool)] = []
        for (index, line) in lines.enumerated() {
            for (at, range) in ranges.enumerated() {
                let part = NSIntersectionRange(range, line.range)
                guard part.length > 0 else { continue }
                parts.append((at, index))
                asks.append((line.line, part, ink))
            }
        }
        var result = [[(line: Int, rect: CGRect)]](repeating: [], count: ranges.count)
        for (((at, index), ask), spot) in zip(zip(parts, asks), LoomShapedLine.spots(asks)) {
            let line = lines[index], metrics = line.line.metrics
            for span in spans(line, ask.range, spot) {
                result[at].append((index, CGRect(x: span.lowerBound + origin(index), y: line.frame.minY - line.frame.height + 2,
                                             width: span.upperBound - span.lowerBound, height: line.frame.height + ceil(metrics.descent - metrics.leading))))
            }
        }
        return result
    }
}
