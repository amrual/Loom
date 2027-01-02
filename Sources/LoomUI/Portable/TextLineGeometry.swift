import Foundation
import LoomCore

struct TextLineGeometry<Line: LoomLineGeometry> {
    let lines: [Line], origins: [CGPoint], lineHeight: CGFloat, string: NSString
    var skipsTokens = false

    func frame(ofLine i: Int) -> CGRect {
        CGRect(x: origins[i].x, y: origins[i].y, width: ceil(lines[i].metrics.inkWidth), height: lineHeight)
    }

    func selectionRects(_ selection: NSRange, maxY: CGFloat? = nil, overTiles: Bool = false, stopsAfterSelection: Bool = true,
                        paintX: ((Int, CGPoint) -> CGFloat)? = nil) -> [CGRect] {
        guard selection.location != NSNotFound, selection.length > 0 else { return [] }
        var rects: [CGRect] = []
        for i in lines.indices {
            let line = lines[i]
            let range = line.characterRange
            if stopsAfterSelection, range.location >= NSMaxRange(selection) { break }
            let part = NSIntersectionRange(range, selection)
            guard part.length > 0 else { continue }
            if let maxY, origins[i].y - lineHeight >= maxY { continue }
            let band = LoomSelectionShapeModel.band(baseline: origins[i].y, lineHeight: lineHeight, metrics: line.metrics)
            func append(_ start: CGFloat, _ end: CGFloat) {
                let y = overTiles ? origins[i].y - lineHeight + 2 : band.y
                var rect = CGRect(x: origins[i].x + start, y: y, width: end - start, height: band.height)
                if overTiles {
                    rect = rect.standardized
                } else if let paintX {
                    rect.origin.x = paintX(i, rect.origin)
                }
                rects.append(rect)
            }
            let spans = line.mixesDirections ? line.runSpans(part, skipsTokens: skipsTokens) : []
            if spans.count > 1 {
                for span in spans { append(span.lowerBound, span.upperBound) }
                continue
            }
            let end = NSMaxRange(part)
            let start = line.caret(at: part.location).primary
            var endOffset = line.caret(at: end).primary
            if let span = spans.first, endOffset != 0, span.upperBound - span.lowerBound > abs(endOffset - start) + 0.5 {
                append(span.lowerBound, span.upperBound)
                continue
            }
            if !overTiles, endOffset == 0, !reachesRightToLeftEnd(line, range: range, end: end) {
                var index = end - 1
                let lower = max(1, range.location)
                while endOffset == 0 && index >= lower {
                    endOffset = line.caret(at: index).primary
                    index -= 1
                }
            }
            append(start, endOffset)
        }
        return rects
    }

    private func reachesRightToLeftEnd(_ line: Line, range: NSRange, end: Int) -> Bool {
        var last = min(NSMaxRange(range), string.length) - 1
        while last >= range.location, let scalar = Unicode.Scalar(string.character(at: last)), CharacterSet.whitespacesAndNewlines.contains(scalar) {
            last -= 1
        }
        guard last >= range.location, last < end else { return false }
        return line.directionRuns.contains { $0.isRightToLeft && NSLocationInRange(last, $0.range) }
    }
}
