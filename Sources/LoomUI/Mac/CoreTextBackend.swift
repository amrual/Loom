import AppKit
import CLoomBridge
import LoomCore

extension LoomCoreTextLayout {
    public func draw(in context: CGContext, at origin: CGPoint) {
        for (line, lineOrigin) in zip(host.lines, host.origins) {
            context.textPosition = CGPoint(x: origin.x + lineOrigin.x, y: origin.y + lineOrigin.y)
            CTLineDraw(line, context)
        }
    }
}

public typealias LoomLabelAlignment = NSTextAlignment
public typealias LoomLabelLineBreak = NSLineBreakMode
public typealias LoomLabelAttachment = NSTextAttachment

extension LoomCoreTextBackend {
    static let hostLayoutVouchedKeys: Set<String> = [kCTRunDelegateAttributeName as String]
    static let storedColorKey = NSAttributedString.Key.foregroundColor

    static func storedColor(_ value: Any?) -> CGColor? {
        (value as? NSColor)?.cgColor
    }

    static func shaped(_ input: NSAttributedString) -> NSAttributedString {
        NSAttributedString(attributedString: input)
    }

    static func label(from source: NSAttributedString) -> Label { Label(storage: source) }
}

extension TextSystem {
    static func prepareGlyphDrawing(emphasized: Bool) {
        guard let context = LoomRasterSpace.context(width: 16, height: 16) else { return }
        context.setAllowsFontSmoothing(false)
        func draw(_ weight: LoomFontWeight) {
            let font = LoomFont.systemFont(ofSize: LoomFont.systemFontSize, weight: weight)
            context.textPosition = CGPoint(x: 0, y: 3)
            CTLineDraw(LoomCoreTextBackend.line("…", font: font), context)
        }
        draw(.regular)
        if emphasized { draw(.semibold) }
    }

    public static func shapeAttributedText(_ text: NSAttributedString, maxWidth: CGFloat, alignment: AttributedTextAlignment, lineLimit: Int? = nil, truncation: CTLineTruncationType = .end, mode: LoomTextLineMode = .standard, vouchedKeys: Set<String> = []) -> LoomHostTextLayout? {
        let label = LoomCoreTextBackend.Label(storage: text)
        guard mode != .textView || (maxWidth.isFinite && maxWidth > 0 && label.firstFont != nil) else { return nil }
        return label.host(label.stacked(width: maxWidth, lineLimit: lineLimit, alignment: alignment, truncation: truncation, mode: mode), vouchedKeys: vouchedKeys)
    }
}

extension PickerEmojiRaster {
    private static let verifiedFont: CTFont? = {
        let line = LoomCoreTextBackend.line("😀", font: .systemFont(ofSize: 26))
        guard let run = (CTLineGetGlyphRuns(line) as? [CTRun])?.first,
              let font = run.font else { return nil }
        guard CTFontCopyPostScriptName(font) as String == ".AppleColorEmojiUI",
              CTFontCopyName(font, kCTFontVersionNameKey) as String? == "22.0d3e2",
              CTFontGetGlyphCount(font) == 3844 else { return nil }
        return font
    }()

    final class Run {
        let font: CTFont
        let glyphs: [CGGlyph]
        let positions: [CGPoint]

        init?(_ line: CTLine) {
            guard let verifiedFont else { return nil }
            let runs = CTLineGetGlyphRuns(line) as NSArray
            guard runs.count == 1 else { return nil }
            let run = runs[0] as! CTRun
            let count = CTRunGetGlyphCount(run)
            guard PickerEmojiPlan.glyphCounts.contains(count), CTRunGetTextMatrix(run).isIdentity,
                  let font = run.font, CFEqual(font, verifiedFont) else { return nil }
            var glyphs = [CGGlyph](repeating: 0, count: count)
            var positions = [CGPoint](repeating: .zero, count: count)
            let range = CFRange(location: 0, length: count)
            CTRunGetGlyphs(run, range, &glyphs)
            CTRunGetPositions(run, range, &positions)
            guard PickerEmojiPlan.accepts(glyphs: glyphs, positions: positions) else { return nil }
            self.font = font
            self.glyphs = glyphs
            self.positions = positions
        }

        func draw(in ctx: CGContext) { CTFontDrawGlyphs(font, glyphs, positions, glyphs.count, ctx) }
    }
}

extension LoomCoreTextBackend.Label {
    public var typesetter: CTTypesetter { CTTypesetterCreateWithAttributedString(storage) }

    private static let newlines = CFCharacterSetCreateWithBitmapRepresentation(nil, CFCharacterSetCreateBitmapRepresentation(nil, CFCharacterSetGetPredefined(.newline)))!

    var containsNewline: Bool {
        guard length > 0 else { return false }
        let text = CFAttributedStringGetString(storage)!
        return CFStringFindCharacterFromSet(text, Self.newlines, CFRange(location: 0, length: length), [], nil)
    }

    var isSingleParagraph: Bool { !contains(Self.paragraphChanges) }
    var keepsDirection: Bool { !contains(Self.directionChanges) }

    private func contains(_ set: CharacterSet) -> Bool {
        CFStringFindCharacterFromSet(CFAttributedStringGetString(storage)!, set as CFCharacterSet, CFRange(location: 0, length: length), [], nil)
    }

    func tailBreaker(at start: Int, paragraphStart: (Int) -> Int) -> LoomTypesetter.Breaker? {
        let text = CFAttributedStringGetString(storage)!
        func latin(_ i: Int) -> Bool {
            let code = CFStringGetCharacterAtIndex(text, i)
            return (65...90).contains(code) || (97...122).contains(code)
        }
        guard start > 128 else { return nil }
        var boundary = start - LoomTypesetter.Breaker.tailLead
        let paragraph = paragraphStart(boundary)
        if latin(paragraph) {
            while boundary > paragraph && !(latin(boundary) && CFStringGetCharacterAtIndex(text, boundary - 1) == 32) {
                boundary -= 1
            }
        } else {
            boundary = paragraph
        }
        return boundary > 0 ? LoomTypesetter.Breaker(tailOf: storage, from: boundary) : nil
    }

    func matches(_ previous: Self, from start: Int, to end: Int) -> Bool {
        guard start < end, end < length, end < previous.length else { return false }
        let range = CFRange(location: start, length: end - start)
        let before = CFStringCreateWithSubstring(nil, CFAttributedStringGetString(previous.storage), range)
        guard CFStringCompareWithOptions(CFAttributedStringGetString(storage), before, range, []) == .compareEqualTo else { return false }
        var index = start
        while index < end {
            var a = CFRange(), b = CFRange()
            let lhs = CFAttributedStringGetAttributes(storage, index, &a)
            let rhs = CFAttributedStringGetAttributes(previous.storage, index, &b)
            guard CFEqual(lhs, rhs) else { return false }
            index = min(a.location + a.length, b.location + b.length)
        }
        return true
    }

    public var size: CGSize { storage.size() }

    public func draw(at point: CGPoint) { storage.draw(at: point) }
    public func draw(in rect: CGRect) { storage.draw(in: rect) }
}

extension LoomCoreTextBackend {

    public static func line(_ text: String, font: LoomFont? = nil, ink: CGColor? = nil, kern: CGFloat? = nil, fromContext: Bool = false) -> CTLine {
        var fields: [NSAttributedString.Key: Any] = [:]
        if let font { fields[.font] = font }
        if let ink { fields[.init(kCTForegroundColorAttributeName as String)] = ink }
        if let kern { fields[.kern] = kern }
        if fromContext { fields[.init(kCTForegroundColorFromContextAttributeName as String)] = true }
        return CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: fields))
    }

    static func ink(_ attributes: NSDictionary) -> Any? {
        attributes[kCTForegroundColorAttributeName] ?? attributes[NSAttributedString.Key.foregroundColor.rawValue]
    }
}

extension LoomCoreTextBackend.Label {
    public func applyPlaceholder(to field: NSTextField) {
        if field.placeholderAttributedString != storage { field.placeholderAttributedString = storage }
    }

    public func draw(in rect: CGRect, context: CGContext, truncates: Bool = false) {
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
        storage.draw(with: rect, options: truncates ? [.usesLineFragmentOrigin, .truncatesLastVisibleLine] : .usesLineFragmentOrigin)
        NSGraphicsContext.restoreGraphicsState()
    }
}

extension LoomCoreTextBackend.Label.Span {
    func applyPlatformFields(into fields: inout [NSAttributedString.Key: Any], fallback: LoomColor?, usesDefault: Bool) {
        if inkFromContext {
            fields[.init(kCTForegroundColorFromContextAttributeName as String)] = true
        } else {
            fields[.foregroundColor] = color?.native ?? fallback?.native ?? (usesDefault ? NSColor.labelColor : nil)
        }
        if alignment != nil || lineBreak != nil {
            let paragraph = NSMutableParagraphStyle()
            if let alignment { paragraph.alignment = alignment }
            if let lineBreak { paragraph.lineBreakMode = lineBreak }
            fields[.paragraphStyle] = paragraph
        }
        fields[.backgroundColor] = background?.native
        fields[.link] = linkValue ?? link
        fields[.attachment] = attachment
    }
}

extension LoomCoreTextBackend {
    static let fromContextKey = NSAttributedString.Key(kCTForegroundColorFromContextAttributeName as String)
}

extension NSMutableAttributedString {
    func applyForeground(_ color: LoomColor, in range: NSRange) {
        recolor(color.native, range)
    }

    func recolor(_ color: Any, _ range: NSRange) {
        removeAttribute(LoomCoreTextBackend.colorKey, range: range)
        addAttribute(.foregroundColor, value: color, range: range)
    }

    func useNativeColors() {
        enumerateAttribute(LoomCoreTextBackend.colorKey, in: NSRange(location: 0, length: length)) { value, range, _ in
            if let color = LoomCoreTextBackend.color(value) { recolor(color.native, range) }
        }
    }
}

extension LoomCoreTextBackend {
    static let colorKey = NSAttributedString.Key(kCTForegroundColorAttributeName as String)

    static func foreground(_ attributes: NSDictionary) -> Any? {
        attributes[NSAttributedString.Key.foregroundColor.rawValue as NSString] ?? attributes[kCTForegroundColorAttributeName as NSString]
    }

    @inline(__always)
    static func color(_ value: Any?) -> CGColor? {
        guard let value else { return nil }
        if CFGetTypeID(value as CFTypeRef) == CGColor.typeID { return (value as! CGColor) }
        if let value = value as? NSColor { return value.cgColor }
        return nil
    }

    @inline(__always)
    static func foregroundColor(_ attributes: NSDictionary) -> CGColor? {
        color(foreground(attributes))
    }

    static func foregroundColor(_ fields: [NSAttributedString.Key: Any]) -> CGColor? {
        foregroundColor(fields as NSDictionary)
    }

    static func singleLineFieldMetrics(_ font: LoomFont) -> (height: CGFloat, baseline: CGFloat) {
        let field = NSTextField()
        field.isBordered = false
        field.drawsBackground = false
        field.cell?.usesSingleLineMode = true
        field.cell?.isScrollable = true
        field.font = font
        field.stringValue = "Hg"
        let height = ceil(field.intrinsicContentSize.height)
        field.frame = NSRect(x: 0, y: 0, width: 200, height: height)
        return (height: height, baseline: field.firstBaselineOffsetFromTop)
    }
}

extension TextBox {
    func drawLegacyStrikes(color: CGColor, in ctx: CGContext) {
        let colors = inkColors
        for (line, o) in zip(lines, origins) {
            let lineRange = line.characterRange
            for strike in legacyStrikes {
                let range = NSIntersectionRange(strike.range, lineRange)
                guard range.length > 0 else { continue }
                let span = StrikeSpan(start: line.caret(at: range.location).primary, end: line.caret(at: NSMaxRange(range)).primary,
                                      lineEnd: line.caret(at: NSMaxRange(lineRange)).primary, lineWidth: LoomTypesetter.lineWidth(line))
                if span.start == 0, !NSLocationInRange(line.character(at: .zero), range) { continue }
                let fill = strike.ink.flatMap { i in colors.flatMap { i < $0.count ? $0[i] : nil } } ?? strike.color ?? color
                ctx.setFillColor(fill)
                ctx.fill(span.rect(origin: o, capHeight: strike.cap))
            }
        }
        ctx.setFillColor(color)
    }
}

extension TextBox {
    func attributed(_ range: NSRange) -> NSAttributedString? {
        guard range.location != NSNotFound, range.length > 0, NSMaxRange(range) <= string.length else { return nil }
        let out = NSMutableAttributedString(string: string.substring(with: range))
        let fontKey = kCTFontAttributeName as NSString
        let strikeKey = NSAttributedString.Key.strikethroughStyle.rawValue as NSString
        for line in lines {
            for run in CTLineGetGlyphRuns(line) as? [CTRun] ?? [] {
                let r = run.characterRange
                let lo = max(r.location, range.location), hi = min(NSMaxRange(r), NSMaxRange(range))
                guard lo < hi else { continue }
                let target = NSRange(location: lo - range.location, length: hi - lo)
                let attributes = CTRunGetAttributes(run) as NSDictionary
                if let font = attributes[fontKey], CFGetTypeID(font as CFTypeRef) == CTFontGetTypeID() {
                    out.addAttribute(.font, value: font as! NSFont, range: target)
                }
                if let strike = attributes[strikeKey] { out.addAttribute(.strikethroughStyle, value: strike, range: target) }
                if attributes[LoomCoreTextBackend.legacyStrikeKey.rawValue as NSString] != nil { out.addAttribute(.strikethroughStyle, value: NSUnderlineStyle.single.rawValue, range: target) }
                if attributes[LoomCoreTextBackend.underlineKey.rawValue as NSString] != nil { out.addAttribute(.underlineStyle, value: NSUnderlineStyle.single.rawValue, range: target) }
            }
        }
        for link in links {
            let lo = max(link.range.location, range.location), hi = min(NSMaxRange(link.range), NSMaxRange(range))
            guard lo < hi else { continue }
            out.addAttribute(.link, value: link.target, range: NSRange(location: lo - range.location, length: hi - lo))
        }
        return out
    }
}

extension LoomShapedLine {
    var inkBounds: CGRect { CTLineGetBoundsWithOptions(self, .useGlyphPathBounds) }

    func draw(in context: CGContext) { CTLineDraw(self, context) }

    func draw(in context: CGContext, at baseline: CGPoint) {
        context.saveGState()
        context.textMatrix = CGAffineTransform(scaleX: 1, y: -1)
        context.textPosition = baseline
        CTLineDraw(self, context)
        context.restoreGState()
    }
}

extension TextBox {
    func runInk(_ attributes: NSDictionary) -> CGColor? {
        if let colors = inkColors, let i = attributes[LoomCoreTextBackend.inkKey.rawValue as NSString] as? Int, i < colors.count { return colors[i] }
        return LoomCoreTextBackend.foregroundColor(attributes)
    }

    var singleInk: CGColor?? {
        if inkResolved { return glyphInk }
        inkResolved = true
        glyphInk = singleInk(lines)
        return glyphInk
    }

    private func singleInk(_ lines: [LoomShapedLine]) -> CGColor?? {
        var first: CGColor?, seen = false
        for line in lines {
            for run in line.glyphRuns {
                let color = runInk(run.attributes)
                if let color, color.alpha == 0 { continue }
                if run.hasColorGlyphs { return .none }
                if seen, first != color { return .none }
                if !seen { first = color; seen = true }
            }
        }
        return .some(first)
    }

    func ink(at place: CGPoint, revealed: Bool, color: CGColor) -> Value {
        func runs(of line: CTLine) -> [CTRun] { (CTLineGetGlyphRuns(line) as? [CTRun] ?? []).filter { CTRunGetGlyphCount($0) > 0 } }
        func head(_ run: CTRun, _ line: Int, _ sides: [CGFloat]) -> [Value] { [.int(NSMaxRange(run.characterRange)), .int(line)] + sides.map { .double($0) } }
        var drawn: [Value] = []
        for run in truncationSource.map(runs(of:)) ?? [] {
            drawn.append(.list(head(run, -1, [0, 0, 0, 0]) + run.stringIndices.flatMap { [.int($0), .double(0), .double(0), .double(0)] as [Value] }))
        }
        for (index, line) in lines.enumerated() where origins.indices.contains(index) {
            for run in runs(of: line) {
                let count = CTRunGetGlyphCount(run), attributes = CTRunGetAttributes(run) as NSDictionary
                guard attributes[LoomCoreTextBackend.truncationTokenKey.rawValue as NSString] == nil, (runInk(attributes) ?? color).alpha > 0 else { drawn.append(.int(count)); continue }
                var positions = [CGPoint](repeating: .zero, count: count), advances = [CGSize](repeating: .zero, count: count), ascent: CGFloat = 0, descent: CGFloat = 0
                CTRunGetPositions(run, CFRange(location: 0, length: count), &positions)
                CTRunGetAdvances(run, CFRange(location: 0, length: count), &advances)
                CTRunGetTypographicBounds(run, CFRange(location: 0, length: count), &ascent, &descent, nil)
                let sides = [origins[index].x + place.x, origins[index].y + place.y, ascent, descent]
                drawn.append(.list(head(run, index, sides) + run.stringIndices.enumerated().flatMap { [.int($1), .double(positions[$0].x), .double(positions[$0].y), .double(advances[$0].width)] as [Value] }))
            }
        }
        let hidden = emojis.map(\.range) + images.map(\.range) + (revealed ? [] : spoilers)
        return .list([.string(string as String), .bool(revealed), .list(hidden.flatMap { [.int($0.location), .int(NSMaxRange($0))] }), .list(drawn)])
    }
}
