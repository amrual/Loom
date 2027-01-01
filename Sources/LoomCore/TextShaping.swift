import CLoomBridge
import Foundation
import LoomGeometry

public struct LoomLineMetrics: Equatable {
    public let width: CGFloat
    public let trailingWhitespace: CGFloat
    public let ascent: CGFloat
    public let descent: CGFloat
    public let leading: CGFloat

    public var inkWidth: CGFloat { width - trailingWhitespace }

    public init(width: CGFloat, trailingWhitespace: CGFloat, ascent: CGFloat, descent: CGFloat, leading: CGFloat) {
        (self.width, self.trailingWhitespace) = (width, trailingWhitespace)
        (self.ascent, self.descent, self.leading) = (ascent, descent, leading)
    }
}

public struct LoomLineCaret: Equatable {
    public let primary: CGFloat
    public let secondary: CGFloat
}

public struct LoomLineExtent: Equatable {
    public let minX: CGFloat
    public let maxX: CGFloat

    public func union(_ other: Self) -> Self {
        Self(minX: min(minX, other.minX), maxX: max(maxX, other.maxX))
    }
}

public struct LoomLineCluster: Equatable {
    public let location: Int
    public let extent: LoomLineExtent

    public init(location: Int, extent: LoomLineExtent) {
        self.location = location
        self.extent = extent
    }
}

public struct LoomLineRun: Equatable {
    public let range: NSRange
    public let extent: LoomLineExtent?
    public let isRightToLeft: Bool
    public let isToken: Bool

    public init(range: NSRange, extent: LoomLineExtent?, isRightToLeft: Bool, isToken: Bool = false) {
        self.range = range
        self.extent = extent
        self.isRightToLeft = isRightToLeft
        self.isToken = isToken
    }
}

package protocol LoomLineGeometry: AnyObject {
    var characterRange: NSRange { get }
    var metrics: LoomLineMetrics { get }
    var startsRightToLeft: Bool { get }
    var containsRightToLeft: Bool { get }
    var mixesDirections: Bool { get }
    var directionRuns: [LoomLineRun] { get }
    func caret(at index: Int) -> LoomLineCaret
    func character(at point: CGPoint) -> Int
    func pen(flush: CGFloat, width: CGFloat) -> CGFloat
}

extension LoomLineGeometry { package var heights: LoomLineMetrics { metrics } }

package struct LoomRunGlyph: Equatable {
    package let index: Int
    package let x: CGFloat
    package let advance: CGFloat
}

package protocol LoomClusteredRun {
    var characterRange: NSRange { get }
    var stringIndices: [Int] { get }
}

package protocol LoomGlyphRun {
    var isRightToLeft: Bool { get }
    var isToken: Bool { get }
    var glyphs: [LoomRunGlyph] { get }
}

extension LoomLineGeometry {
    package func visualSpans(_ range: NSRange, skipsTokens: Bool = false, at known: LoomShapedLine.Spot? = nil) -> [ClosedRange<CGFloat>] {
        let spans = mixesDirections ? runSpans(range, skipsTokens: skipsTokens, at: known) : []
        guard spans.isEmpty else { return spans }
        let start = known?.start.primary ?? caret(at: range.location).primary, end = known?.end.primary ?? caret(at: NSMaxRange(range)).primary
        return [min(start, end)...max(start, end)]
    }

    package func runSpans(_ selection: NSRange, skipsTokens: Bool = false, in runs: [LoomLineRun]? = nil, at known: LoomShapedLine.Spot? = nil) -> [ClosedRange<CGFloat>] {
        let spans = (runs ?? directionRuns).compactMap { run -> ClosedRange<CGFloat>? in
            let part = NSIntersectionRange(selection, run.range)
            guard part.length > 0, let extent = run.extent, !(skipsTokens && run.isToken) else { return nil }
            let (leading, trailing) = run.isRightToLeft ? (extent.maxX, extent.minX) : (extent.minX, extent.maxX)
            let start = part.location == run.range.location ? leading : known?.start.primary ?? caret(at: part.location).primary
            let end = NSMaxRange(part) == NSMaxRange(run.range) ? trailing : known?.end.primary ?? caret(at: NSMaxRange(part)).primary
            return start == end ? nil : min(start, end)...max(start, end)
        }
        return spans.sorted { $0.lowerBound < $1.lowerBound }.reduce(into: []) { joined, span in
            guard let last = joined.last, span.lowerBound <= last.upperBound + 0.5 else { return joined.append(span) }
            joined[joined.count - 1] = last.lowerBound...max(last.upperBound, span.upperBound)
        }
    }
}

extension LoomShapedLine {
    package func mediaFrame(of range: NSRange, at spot: Spot, metrics: LoomLineMetrics, truncated: Bool = true) -> CGRect? {
        let start = spot.start, ink = spot.ink
        if characterRange.location != range.location, start.primary == 0, truncated || (ink?.minX ?? 0) <= 0 { return nil }
        let left = floor(ink?.minX ?? start.secondary), right = ceil(ink?.maxX ?? spot.end.secondary)
        guard abs(right - left) < 200 else { return nil }
        return LoomInlineMediaFrame.rect(from: min(left, right), to: max(left, right), ascent: metrics.ascent, descent: metrics.descent)
    }
}

public struct LoomDecorationRun {
    public let font: LoomFont?
    public let color: LoomColor?
    public let strikethrough: Bool
    public let underline: Bool

    public init(font: LoomFont?, color: LoomColor?, strikethrough: Bool, underline: Bool) {
        self.font = font
        self.color = color
        self.strikethrough = strikethrough
        self.underline = underline
    }
}

public struct LoomParagraphFlow {
    public struct Row {
        public let line: LoomShapedLine
        public let location: Int
        public let length: Int
        public let x: CGFloat
        public let y: CGFloat
        public let boxed: Bool

        public init(line: LoomShapedLine, location: Int, length: Int, x: CGFloat, y: CGFloat, boxed: Bool) {
            (self.line, self.location, self.length, self.x, self.y, self.boxed) = (line, location, length, x, y, boxed)
        }
    }

    public let rows: [Row]
    public let boxes: [LoomBlockBackdrop]
    public let width: CGFloat
    public let height: CGFloat
    public let boxWidth: CGFloat
    public let truncated: Bool

    public init(rows: [Row], boxes: [LoomBlockBackdrop], width: CGFloat, height: CGFloat, boxWidth: CGFloat, truncated: Bool) {
        (self.rows, self.boxes, self.width, self.height, self.boxWidth, self.truncated) = (rows, boxes, width, height, boxWidth, truncated)
    }
}

public protocol LoomParagraphText {
    var length: Int { get }
    var firstFont: LoomFont? { get }
    func ellipsis(font: LoomFont, color: LoomColor) -> LoomShapedLine
    func layParagraph(ask: LoomLabelAsk, options: LoomBlockOptions, blocks: [LoomLayoutBlock],
                      mark: (_ at: Int) -> LoomShapedLine) -> LoomParagraphFlow?
    func forEachDecorationRun(in range: NSRange, _ body: (NSRange, LoomDecorationRun) -> Void)
}
