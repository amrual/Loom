import Foundation
import LoomCore

struct TextSelection {
    static let look = 0, drag = -1, grow = -2, keep = -3, set = -4

    public weak var element: Element?
    let text: String
    let range: Range<Int>
    let others: Int

    var isEmpty: Bool { range.isEmpty && others < 2 }
    var selected: String { LoomShownTextSelection.copy(in: text, utf8: range) ?? "" }
}

protocol ScreenTextHost: AnyObject {
    var holdsHostedTextSelection: Bool { get }
    func takesCopy(_ text: String, ofSelection: Bool) -> Bool
    func keepsTextSelection(in selected: Element, pressing element: Element) -> Bool
    func pressed(onText: Bool, extending: Bool)
    func takePointerFocus()
    func opensTextMenu(_ element: Element, at local: CGPoint, _ pointed: PointedText, anywhere: Bool) -> Bool?
}

struct PointedText {
    let text: String
    var isOnLetters = false, isInside = false, isConcealed = false, hasLinks = false, touchesSpoiler = false
    var link: (target: String, header: String?, range: Range<Int>?, frame: CGRect)?
}

extension String {
    func bytes(_ range: NSRange) -> Range<Int>? {
        guard range.location >= 0, let range = Range(range, in: self) else { return nil }
        let start = utf8.distance(from: utf8.startIndex, to: range.lowerBound)
        return start..<start + utf8.distance(from: range.lowerBound, to: range.upperBound)
    }

    func units(_ bytes: Range<Int>) -> NSRange {
        let start = utf8.index(utf8.startIndex, offsetBy: bytes.lowerBound)
        return NSRange(start..<utf8.index(start, offsetBy: bytes.count), in: self)
    }
}

extension Typesetter {
    public struct Placed {
        let content: Content
        let block: TextBlock
        let align: Align
        let width: Double
        let origin: CGPoint

        var text: String { content.spans.map(\.text).joined() }
        var string: String { text == "\u{200b}" ? "" : text }

        private var lineHeight: CGFloat { CGFloat(content.lineHeight ?? (block.ascent + block.descent).rounded(.down)) }

        var backgrounds: [(figure: LoomBackgroundFigure, color: Ink)] {
            guard !content.backgrounds.isEmpty else { return [] }
            let lines = (0..<block.lines).map { line in
                (NSRange(location: block.start(line), length: block.end(line) - block.start(line)), CGPoint(x: block.lead(line, width: width, align: align), y: block.baselines[line]))
            }
            return LoomSpanBackground.figures(content.backgrounds, lines: lines, lineHeight: lineHeight, metrics: { block.lineMetrics[$0] }) { line, range, _ in
                let extent = block.extent(line, range.location..<NSMaxRange(range))
                return (CGFloat(extent.left), CGFloat(extent.right), CGFloat(extent.gap))
            }
        }

        func rects(_ range: Range<Int>) -> [CGRect] {
            block.rects(range.lowerBound, range.upperBound) { CGPoint(x: Double(origin.x) + block.lead($0, width: width, align: align), y: Double(origin.y)) }
        }
    }

    func placed(_ e: Element) -> Placed { placed(e, text(e)) }

    func placed(_ e: Element, _ text: ElementText) -> Placed {
        let s = e.style
        let width = e.frame.width - s.padding.horizontal, height = e.frame.height - s.padding.top - s.padding.bottom
        let block = block(e, text, width: width)
        return Placed(content: text.content, block: block, align: s.textAlign, width: Double(width),
                      origin: CGPoint(x: s.padding.leading, y: s.padding.top + max(0, ((height - block.size.height) / 2).rounded())))
    }
}
