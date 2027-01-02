import CLoomBridge
import Foundation
import LoomGeometry

public enum LoomTextShapers {
    private static let lock = NSLock()
    private final class Estimated: LoomTextShaper {}
    private static let estimated = Estimated()
    private static var installed: LoomTextShaper?
    private static var changes = 0

    package static var revision: Int { lock.withLock { changes } }

    public static var current: LoomTextShaper {
        get { lock.withLock { installed } ?? estimated }
        set {
            lock.withLock {
                installed = newValue
                changes += 1
            }
        }
    }

    public static func reset() {
        lock.withLock {
            installed = nil
            changes += 1
        }
    }
}

public struct LoomStackedLines {
    public let lines: [LoomClusterLine]
    public let origins: [CGPoint]
    public let size: CGSize
    public let lineHeight: CGFloat
    public let truncated: Bool

    public init?(_ text: LoomClusterText, maxWidth: CGFloat, alignment: LoomTextAlignment = .leading, lineLimit: Int? = nil,
                 truncation: LoomTextTruncation = .end, mode: LoomTextLineMode = .standard,
                 alignsToSystemBaseline: Bool = true) {
        guard let font = text.firstFont else { return nil }
        let height = LoomTextBaseline.lineHeight(font), spacing = LoomTextBaseline.spacing(lineHeight: height)
        var ask = LoomLabelAsk()
        (ask.length, ask.width, ask.height, ask.spacing) = (-1, Double(maxWidth), Double(height), Double(spacing))
        ask.lift = alignsToSystemBaseline ? Double(LoomTextBaseline.lift(font, lineHeight: height, spacing: spacing)) : 0
        ask.stack = LoomLabelStack(limit: lineLimit ?? 0, mode: mode.rawValue)
        (ask.alignment, ask.truncation) = (alignment.rawValue, truncation.rawValue)
        let rows = max(0, min(text.length, lineLimit.flatMap { $0 > 0 ? $0 : nil } ?? 64))
        guard let stacked = text.breaker().lay(ask, rows: rows, places: text.length + 8, mark: { index, styled in
            var range = NSRange()
            let style = text.style(at: index, effectiveRange: &range)
            if styled, let style { return text.mark("…", style: style) }
            return text.mark("…", font: mode == .standard ? font : style?.font ?? font, color: style?.color ?? .black)
        }) else { return nil }
        lines = stacked.lines
        truncated = stacked.answer.truncated
        lineHeight = height
        size = CGSize(width: stacked.answer.width, height: stacked.answer.height)
        origins = stacked.rows.map { CGPoint(x: $0.x, y: $0.y) }
    }

    package static func placement<Line: LoomLineGeometry>(_ lines: [Line], width: CGFloat, stacking: LoomLabelStacking) -> (CGSize, [CGPoint]) {
        let origins = lines.enumerated().map { index, line in
            let rtl = stacking.ltr != stacking.rtl && (index + 1 == stacking.containsAt ? line.containsRightToLeft : line.startsRightToLeft)
            let flush = CGFloat(rtl ? stacking.rtl : stacking.ltr)
            let x = stacking.skipLeading && flush == 0 ? 0 : line.pen(flush: flush, width: width)
            return CGPoint(x: x, y: CGFloat(Double(index) * stacking.advance + stacking.first))
        }
        return (CGSize(width: width, height: CGFloat(Double(lines.count) * stacking.advance)), origins)
    }
}
