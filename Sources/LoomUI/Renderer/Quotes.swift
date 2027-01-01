import Foundation
import LoomCore

struct Quoted: Hashable {
    let range: NSRange
    let quote: LoomQuote
    let title: Span?
}

struct QuoteBox {
    let frame: CGRect
    let title: TextBlock?

    var header: CGRect? { TextQuoteMetrics.headerFrame(in: frame, hasHeader: title != nil) }
}

extension TextBlock {
    func shift(width: Double, align: Align) -> Double {
        let free = max(0, width - Double(size.width))
        switch align {
        case .center: return smooth ? free / 2 : (free / 2).rounded()
        case .end: return free
        default: return 0
        }
    }
}

extension Typesetter {
    func quoted(_ rich: LoomRichText, _ font: FontSpec) -> [Quoted] {
        var font = font
        font.weight = "medium"
        return rich.quotes.map { range, quote in
            Quoted(range: range, quote: quote, title: quote.header.flatMap { $0.isEmpty ? nil : Span(text: $0, face: palette.face(font)) })
        }
    }
}
