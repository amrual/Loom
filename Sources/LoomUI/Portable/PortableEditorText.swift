#if LOOM_PORTABLE
import Foundation
import LoomCore

public final class LoomEditorText {
    let layout: TextEditorLines
    var refresh: () -> Void = {}

    public convenience init(width: CGFloat, padding: CGFloat = 5) {
        self.init(TextEditorLines(width: width, padding: padding, formatted: true))
    }

    init(_ layout: TextEditorLines) { self.layout = layout }

    public var text: NSMutableAttributedString { layout.storage }

    public var width: CGFloat {
        get { layout.width }
        set { layout.width = min(newValue, TextEditorLines.unlimited) }
    }

    public var padding: CGFloat {
        get { layout.padding }
        set { layout.padding = newValue }
    }

    public var rules: LoomEditorLineRules? {
        get { layout.rules }
        set { layout.rules = newValue }
    }

    public var isOneLine: Bool {
        get { layout.isOneLine }
        set {
            layout.isOneLine = newValue
            refresh()
        }
    }

    public var usedRect: CGRect {
        let used = layout.used
        return used.isNull ? .zero : used
    }

    public var firstBaseline: CGPoint? {
        layout.row(at: 0).map { CGPoint(x: $0.bounds.minX, y: $0.baseline) }
    }

    public var lines: [(range: NSRange, used: CGRect)] { layout.rows.map { ($0.row, $0.used) } }

    public var endsWithEmptyLine: Bool { layout.lastEmptyLine.height > 0 }

    public func invalidate() {
        layout.invalidate()
        refresh()
    }

    public func segments(of range: NSRange) -> [(range: NSRange, bounds: CGRect, line: CGRect)] {
        layout.places(NSIntersectionRange(range, layout.whole)).segments.map { ($0.range, $0.bounds, $0.line) }
    }

    public func boxes(of range: NSRange) -> [CGRect] { layout.places(NSIntersectionRange(range, layout.whole)).segments.map(\.box) }

    public func range(in area: CGRect) -> NSRange {
        let shown = layout.rows.filter { $0.line.minY < area.maxY && $0.line.maxY > area.minY }.map(\.row)
        guard let first = shown.first, let last = shown.last else { return NSRange(location: 0, length: 0) }
        return NSUnionRange(first, last)
    }

    public func index(at point: CGPoint) -> Int { layout.hit(point).letter }

    public func setInk(_ color: LoomColor?, in range: NSRange) {
        layout.setInk(color, in: NSIntersectionRange(range, layout.whole))
        refresh()
    }

    public func draw(_ range: NSRange, at origin: CGPoint) {
        guard let canvas = LoomTextCanvas.current else { return }
        let shown = NSIntersectionRange(range, layout.whole)
        guard shown.length > 0, let drawing = layout.drawing(in: layout.used, scale: 1, showing: shown) else { return }
        canvas.add(drawing, size: drawing.size, at: origin)
    }
}

public final class LoomFormattedText {
    public struct Line {
        public let paragraph: Int
        public let range: NSRange
        public let frame: CGRect
        public let baseline: CGFloat
    }

    private let layout: TextEditorLines
    private var hidden: [NSRange] = []
    public var onEdit: (() -> Void)?

    public init(_ text: NSAttributedString, width: CGFloat) {
        layout = TextEditorLines(width: min(width, TextEditorLines.unlimited), formatted: true)
        layout.setText(text)
        layout.onEdit = { [weak self] _, _, _, _ in self?.onEdit?() }
    }

    public var text: NSMutableAttributedString { layout.storage }

    public var width: CGFloat {
        get { layout.width }
        set { layout.width = min(newValue, TextEditorLines.unlimited) }
    }

    public var height: CGFloat { layout.used.isNull ? 0 : layout.used.maxY }

    public func invalidate() { layout.invalidate() }

    public func hide(_ ranges: [NSRange]) {
        hidden = ranges
        layout.setInk(nil, in: layout.whole)
        for range in ranges { layout.setInk(.clear, in: NSIntersectionRange(range, layout.whole)) }
    }

    public func segments(of range: NSRange) -> [CGRect] {
        guard range.length == 0 else { return layout.places(NSIntersectionRange(range, layout.whole)).segments.map(\.bounds) }
        return [layout.places(NSRange(location: min(range.location, text.length), length: 0)).stem]
    }

    public func visitLines(_ visit: (Line) -> Bool) {
        let characters = text.string as NSString
        var paragraph = NSRange(location: 0, length: 0)
        for line in layout.rows {
            if line.row.location >= NSMaxRange(paragraph) { paragraph = characters.paragraphRange(for: NSRange(location: line.row.location, length: 0)) }
            guard visit(Line(paragraph: paragraph.location, range: line.row, frame: line.used, baseline: line.baseline)) else { return }
        }
    }

    public func index(at point: CGPoint) -> Int { layout.hit(point).nearest }

    public func paint(at origin: CGPoint) -> LoomContextPaint {
        let lines = text.length > 0 ? layout.drawing(in: layout.used, scale: 1) : nil, pictures = pictures
        return lines == nil && pictures.isEmpty ? .group([]) : .text(LoomContextText(lines, pictures: pictures, at: origin))
    }

    private var pictures: [LoomContextTexts.Picture] {
        layout.attachmentFrames().compactMap { place in
            guard let image = place.attachment.picture, !hidden.contains(where: { NSLocationInRange(place.range.location, $0) }) else { return nil }
            return (image, place.frame)
        }
    }
}

public struct LoomEditorParagraph: Hashable {
    public var alignment: LoomLabelAlignment = .natural
    public var firstIndent: CGFloat = 0
    public var indent: CGFloat = 0
    public var spacingBefore: CGFloat = 0
    public var spacingAfter: CGFloat = 0
    public var lineHeightMultiple: CGFloat = 0

    public init() {}

    public var attribute: AnyObject {
        var style = alignment.paragraph
        (style.firstIndent, style.indent, style.spacingBefore) = (firstIndent, indent, spacingBefore)
        (style.spacing, style.lineHeightMultiple) = (spacingAfter, lineHeightMultiple)
        return TextEditorParagraphValue(style)
    }
}
#endif
