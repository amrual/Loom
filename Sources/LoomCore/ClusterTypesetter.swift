#if !(canImport(AppKit) && canImport(CoreText))
import Foundation

extension LoomTypesetter {
    public typealias Breaker = LoomClusterBreaker

    package static let spacerKey = NSAttributedString.Key("CTRunDelegate")

    package static func field(_ spacer: LoomTextSpacer) -> Any? { Double(spacer.width) }

    public static func lineWidth(_ line: LoomClusterLine) -> CGFloat { line.metrics.inkWidth }

    package static func truncated(_ line: LoomClusterLine, width: CGFloat, truncation: LoomTextTruncation, token: LoomClusterLine) -> LoomClusterLine? {
        line.truncated(to: width, truncation: truncation, token: token)
    }
}

public struct LoomShapedRun {
    public let range: NSRange
    public let isRightToLeft: Bool
    public let attributes: [NSAttributedString.Key: Any]
}

extension LoomClusterLine {
    public var runs: [LoomShapedRun] {
        var parts: [(first: Glyphs, range: NSRange)] = []
        for glyph in glyphs {
            if let (first, range) = parts.last, first.continues(in: glyph), glyph.isRightToLeft ? NSMaxRange(glyph.range) == range.location : NSMaxRange(range) == glyph.range.location {
                parts[parts.count - 1].range = NSUnionRange(range, glyph.range)
            } else {
                parts.append((glyph, glyph.range))
            }
        }
        return parts.map { LoomShapedRun(range: $0.range, isRightToLeft: $0.first.isRightToLeft, attributes: $0.first.attributes) }
    }
}

private extension LoomClusterLine.Glyphs {
    func continues(in next: Self) -> Bool {
        let other = next.style
        return isRightToLeft == next.isRightToLeft && isToken == next.isToken && hasColor == next.hasColor && style.font == other.font && style.color == other.color && style.kern == other.kern
            && style.strikethrough == other.strikethrough && style.underline == other.underline && style.attachment == nil && other.attachment == nil
    }

    var attributes: [NSAttributedString.Key: Any] {
        var fields: [NSAttributedString.Key: Any] = [.font: hasColor ? style.font.coloringGlyphs : style.font]
        fields[.foregroundColor] = style.color
        if style.kern != 0 { fields[.kern] = style.kern }
        if style.strikethrough { fields[.strikethroughStyle] = 1 }
        if style.underline { fields[.underlineStyle] = 1 }
        fields[LoomTypesetter.spacerKey] = style.attachment.map(Double.init)
        return fields
    }
}

extension LoomClusterLine {
    package static func offsets(_ asks: [(line: LoomClusterLine, range: NSRange)], in text: NSString) -> [(start: CGFloat, end: CGFloat)] {
        spots(asks.map { ($0.line, $0.range, false) }).map { ($0.start.primary, $0.end.primary) }
    }

    package func leftToRightSpan(of range: NSRange, in text: NSString) -> ClosedRange<CGFloat>? {
        guard !containsRightToLeft else { return nil }
        let start = caret(at: range.location).primary, end = caret(at: NSMaxRange(range)).primary
        return min(start, end)...max(start, end)
    }

    package func directionRuns(splitAt borders: [Int]) -> [LoomLineRun] {
        directionRuns.flatMap { run in
            let end = NSMaxRange(run.range)
            let cuts = [run.range.location] + borders.filter { $0 > run.range.location && $0 < end } + [end]
            return zip(cuts, cuts.dropFirst()).map { start, end in
                let part = NSRange(location: start, length: end - start)
                return LoomLineRun(range: part, extent: glyphExtent(of: part), isRightToLeft: run.isRightToLeft, isToken: run.isToken)
            }
        }
    }

    package func keepsGlyphs(recoloredAt borders: [Int], in text: NSString) -> Bool {
        borders.allSatisfy { border in
            !NSLocationInRange(border, characterRange) || border == characterRange.location || glyphs.contains { $0.isToken || $0.range.location == border }
        }
    }

    package func runEdge(at index: Int) -> CGFloat? {
        guard let run = directionRuns.first(where: { $0.range.location == index }), !run.isRightToLeft else { return nil }
        return run.extent?.minX
    }

    package func edge(insideRunAt index: Int) -> CGFloat? {
        glyphs.first { !$0.isToken && $0.range.location == index }?.x
    }
}
#endif
