#if LOOM_PORTABLE
import Foundation
import LoomCore

extension TextSystem {
    static func fieldMetrics(_ font: LoomFont) -> (height: CGFloat, baseline: CGFloat)? {
        let line = LoomFieldLine(ascent: font.lineAscent, descent: font.lineDescent)
        return (line.height, line.baseline)
    }

    static func naturalSymbolSize(_ style: borrowing Style, font: FontSpec) -> CGSize? { nil }
}

extension LoomMultilineField {
    static func lineHeight(_ font: LoomFont) -> CGFloat { ceil(font.lineAscent + font.lineDescent) }

    static func lines(_ text: String, font: LoomFont, width: CGFloat, limit: Int) -> Int {
        let label = LoomCoreTextBackend.Label(text, font: font), breaker = label.breaker
        var count = 0, start = 0
        while start < label.length, count < limit {
            start += breaker.count(at: start, width: max(1, width))
            count += 1
        }
        if text.hasSuffix("\n") { count += 1 }
        return min(max(1, count), max(1, limit))
    }
}

extension TextBox {
    func inkSpan(_ line: LoomShapedLine, at origin: CGPoint) -> (top: CGFloat, bottom: CGFloat) {
        let bounds = LoomEmbeddedText.inkBounds(lines: [line], origins: [origin])
        return bounds.isNull ? (origin.y, origin.y) : (bounds.minY - CGFloat(TextBox.inkPad), bounds.maxY + CGFloat(TextBox.inkPad))
    }
}
#endif
