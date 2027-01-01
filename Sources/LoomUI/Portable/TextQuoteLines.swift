import CLoomBridge
import Foundation
import LoomCore

extension TextSystem {
    static func quotedLines(_ breaker: LoomTypesetter.Breaker, width: CGFloat, limit: Int, quotes: [(range: NSRange, quote: LoomQuote)], lineHeight: CGFloat, spacing: CGFloat, truncation: Int, attrs: LoomCoreTextBackend.Style, font: FontSpec, theme: LoomTheme) -> (lines: [LoomShapedLine], origins: [CGPoint], width: CGFloat, height: CGFloat, truncated: Bool, boxes: [TextQuote], source: LoomShapedLine?) {
        let headers = quoteHeaderLines(quotes, font: font, theme: theme)
        let lift = attrs.font.map { LoomTextBaseline.lift($0, lineHeight: lineHeight, spacing: spacing) } ?? 0
        let blocks = quotes.indices.map { id in
            let (range, quote) = quotes[id], hasHeader = quote.header != nil
            return LoomLayoutBlock(start: range.location, length: range.length, id: id, padding: Double(quote.space), trailing: TextQuoteMetrics.gap,
                                   header: hasHeader ? TextQuoteMetrics.headerSpace : 0, headerWidth: Double(headers[id]?.width ?? 0), measured: hasHeader)
        }
        let length = breaker.length
        let options = LoomBlockOptions(length: length, limit: limit == .max ? 0 : limit, width: width, lineHeight: lineHeight, spacing: spacing, lift: lift, offset: 0, cutWidth: 0, cutHeight: 0,
                                       leadingCut: false, hasCut: false, quote: true, clips: truncation == Int(TextKey.clip), textView: false)
        var ask = LoomLabelAsk()
        (ask.length, ask.width, ask.truncation) = (-1, options.width, UInt8(truncation))
        #if LOOM_PORTABLE && !canImport(CoreText)
        let laid = breaker.lay(ask, options: [options], blocks: blocks, rows: options.limit > 0 ? options.limit : max(1, min(length, 64)), places: length + 8) { _, _ in attrs.truncationToken }
        let answer = laid?.answer
        #else
        let laid = breaker.lay(ask, options: [options], blocks: blocks) { _, _ in attrs.truncationToken }
        let answer = laid?.found
        #endif
        guard let laid, let answer else { return ([], [], 0, lineHeight + spacing, false, [], nil) }
        let boxes = laid.boxes.map { box in
            let quote = quotes[box.index].quote
            let header = headers[box.index]
            return TextQuote(frame: CGRect(x: 0, y: box.y, width: answer.boxWidth, height: box.height), color: theme.color(quote.color, default: "accent"), secondary: quote.secondary.map { theme.color($0, default: "accent") }, tertiary: quote.tertiary.map { theme.color($0, default: "accent") }, icon: quote.icon.flatMap { theme.images?($0) },
                             code: quote.code, header: header?.line, headerText: quote.header, headerAscent: header?.ascent ?? 0, headerHeight: header?.height ?? 0, link: quote.link)
        }
        return (laid.lines, laid.rows.map { CGPoint(x: $0.x, y: $0.y) }, answer.width, answer.height, answer.truncated, boxes, laid.source)
    }

    static func quoteHeaderLines(_ quotes: [(range: NSRange, quote: LoomQuote)], font: FontSpec, theme: LoomTheme) -> [(line: LoomShapedLine, width: CGFloat, ascent: CGFloat, height: CGFloat)?] {
        guard quotes.contains(where: { $0.quote.header != nil }) else { return Array(repeating: nil, count: quotes.count) }
        var spec = font
        spec.weight = "medium"
        let font = theme.font(spec)
        return quotes.map { entry in
            guard let title = entry.quote.header, !title.isEmpty else { return nil }
            let line = LoomCoreTextBackend.line(title, font: font, ink: theme.color(entry.quote.color, default: "accent"))
            return (line, ceil(line.metrics.width), font.ascender, ceil(font.ascender - font.descender))
        }
    }
}
