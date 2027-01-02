import CLoomBridge
import CLoomHost
import Foundation
import LoomCore
import LoomGeometry

struct Span: Hashable {
    var text: String
    var face: Face
    var flags: UInt32 = 0
    var ink = Ink(0, 0, 0)
    var gap = 0.0
    var kern = 0.0
    var attachment: Double?
    var legacyStrike = false

    static func == (lhs: Self, rhs: Self) -> Bool {
        lhs.face == rhs.face && lhs.flags == rhs.flags && lhs.legacyStrike == rhs.legacyStrike && lhs.ink == rhs.ink && lhs.gap == rhs.gap
            && lhs.kern == rhs.kern && lhs.attachment == rhs.attachment && lhs.text.utf8.elementsEqual(rhs.text.utf8)
    }

    func hash(into hasher: inout Hasher) {
        let text = text.utf8
        hasher.combine(text.suffix(16).reduce(UInt64(text.count)) { $0 &* 257 &+ UInt64($1) })
        hasher.combine(ink.packed)
    }

    func shapes(like other: Self) -> Bool {
        face == other.face && flags & 1 == other.flags & 1 && kern == other.kern && gap == 0 && other.gap == 0
            && attachment == nil && other.attachment == nil
    }
}

final class TextLayout {
    let size: CGSize
    let truncated: Bool
    let baselines: [Double]
    let height: Double
    let ascent: Double
    let descent: Double
    let lineMetrics: [LoomLineMetrics]
    let boxes: [(frame: CGRect, quote: Int)]
    let face: Face
    let insets: [Double]
    let indent: LoomFirstLineIndent
    let ranges: [LoomTextRow]
    var bounds: [Range<Int>] { ranges.map { Int($0.start)..<Int($0.end) } }
    let cuts: [Range<Int>?]
    let rightToLeft: [Bool]
    let fillsWidth: Bool
    let runsRightToLeft: Bool
    let ellipsisAt: Int?
    private let servedWidths: Range<CGFloat>?
    fileprivate var stamp = 0
    init(_ key: Typesetter.Key, titles: [CGFloat?] = [], shaper: HostTextShaper, rows: inout [LoomLaidLine]) {
        let face = key.base ?? key.spans.first?.face ?? Face(family: "", size: 13, weight: 400)
        self.face = face
        let ask = LoomLayAsk(width: key.width, indent: key.indent, line_height: key.lineHeight ?? -1, limit: UInt32(clamping: max(0, key.limit)),
                             cut: UInt8(key.truncation.rawValue), indents_from_right: key.indentsFromRight, editing: key.editing, in_field: false)
        let borrowed = loom_ink_begin()
        defer { if borrowed { loom_ink_end() } }
        for span in key.spans where span.face.features != 0 { _ = shaper.metrics(span.face) }
        let quotes = zip(key.quotes, titles).map { quoted, title in
            LoomLayQuote(start: UInt32(quoted.range.location), end: UInt32(NSMaxRange(quoted.range)), space: quoted.quote.space,
                         title: Double(title ?? 0), header: quoted.quote.header != nil)
        }
        var placed = [LoomLaidQuote](repeating: LoomLaidQuote(), count: quotes.count)
        var answer: LoomLaidText
        repeat {
            TextBlock.push(key, face: face)
            answer = loom_text_lay_lines(ask, quotes, quotes.count, &rows, rows.count, &placed)
            guard Int(answer.lines) > rows.count else { break }
            rows = [LoomLaidLine](repeating: LoomLaidLine(), count: Int(answer.lines))
        } while true
        let lines = rows[..<Int(answer.lines)]
        size = CGSize(width: answer.width, height: answer.height)
        (truncated, height, ascent, descent) = (answer.truncated, answer.advance, answer.ascent, answer.descent)
        lineMetrics = lines.map { LoomLineMetrics(width: CGFloat($0.advance), trailingWhitespace: CGFloat($0.trailing), ascent: CGFloat($0.ascent), descent: CGFloat($0.descent), leading: 0) }
        ranges = lines.map(\.row)
        cuts = ranges.map { $0.cut ? Int($0.head)..<Int($0.tail) : nil }
        baselines = lines.map(\.baseline)
        insets = lines.map(\.x)
        rightToLeft = key.editing || key.natural ? lines.map(\.right_to_left) : []
        runsRightToLeft = answer.runs_right_to_left
        ellipsisAt = answer.ellipsis == UInt32.max ? nil : Int(answer.ellipsis)
        fillsWidth = key.editing
        boxes = placed.prefix(Int(answer.boxes)).map { (CGRect(x: $0.x, y: $0.y, width: $0.width, height: $0.height), Int($0.quote)) }
        indent = LoomFirstLineIndent(CGFloat(key.indent), in: CGFloat(key.width), fromRight: key.indentsFromRight)
        servedWidths = answer.lower < answer.upper ? CGFloat(answer.lower)..<CGFloat(answer.upper) : nil
    }

    func serves(_ width: CGFloat) -> Bool { servedWidths?.contains(min(width, .greatestFiniteMagnitude)) == true }
}

public final class TextBlock {
    let layout: TextLayout
    let smooth: Bool
    let id: UInt32
    let widths: [Double]
    let quotes: [QuoteBox]
    private let intervalCounts: [UInt32]
    private var rows: [LoomTextRow] { layout.ranges }
    var stamp = 0 { didSet { layout.stamp = stamp } }

    var lines: Int { rows.count }
    public var size: CGSize { layout.size }
    var truncated: Bool { layout.truncated }
    var baselines: [Double] { layout.baselines }
    var height: Double { layout.height }
    var ascent: Double { layout.ascent }
    var descent: Double { layout.descent }
    var lineMetrics: [LoomLineMetrics] { layout.lineMetrics }
    var runsRightToLeft: Bool { layout.runsRightToLeft }
    var cut: Range<Int>? { layout.cuts.last ?? nil }
    var isOutdated: Bool { loom_text_is_outdated(id) || quotes.contains { $0.title?.isOutdated == true } }
    private var insets: [Double] { layout.insets }
    private var rightToLeft: [Bool] { layout.rightToLeft }
    private var fillsWidth: Bool { layout.fillsWidth }

    fileprivate init(_ key: Typesetter.Key, titles: [TextBlock?] = [], layout: TextLayout) {
        (self.layout, smooth) = (layout, key.smooth)
        quotes = layout.boxes.map { QuoteBox(frame: $0.frame, title: titles[$0.quote]) }
        let borrowed = loom_ink_begin()
        defer { if borrowed { loom_ink_end() } }
        Self.push(key, face: layout.face, ellipsis: layout.ellipsisAt)
        var rows = layout.ranges
        let id = loom_text_end_rows(&rows, rows.count)
        self.id = borrowed ? 0 : id
        intervalCounts = rows.map(\.intervals)
        widths = rows.map { Double($0.width) }
    }

    fileprivate static func push(_ key: Typesetter.Key, face: Face, ellipsis: Int? = nil) {
        let ink = key.spans.first?.ink ?? Ink(0, 0, 0)
        loom_text_begin(face.family, Float(face.size), Float(face.weight), face.flags, ink.packed, ellipsis.map(UInt32.init) ?? .max)
        for span in key.spans {
            let flags = span.legacyStrike ? span.flags & ~4 : span.flags
            let attachment = LoomAttachmentWidth(present: span.attachment != nil, width: Float(span.attachment ?? 0))
            loom_text_span(HostTextShaper.plain(span.text), span.face.family, Float(span.face.size), Float(span.face.weight), flags | span.face.flags,
                           span.ink.packed, Float(span.gap), Float(span.kern), attachment)
        }
    }

    deinit {
        loom_text_free(id)
    }

    func x(_ line: Int, _ byte: Int) -> Double { Double(loom_text_x(id, UInt32(line), UInt32(byte))) }
    func glyph(_ line: Int, _ byte: Int) -> (left: Double, right: Double) {
        let glyph = loom_text_glyph(id, UInt32(line), UInt32(byte))
        return (Double(glyph.left), Double(glyph.right))
    }
    func start(_ line: Int) -> Int { rows.indices.contains(line) ? Int(rows[line].start) : 0 }
    func end(_ line: Int) -> Int { rows.indices.contains(line) ? Int(rows[line].end) : 0 }

    func lead(_ line: Int, width: Double, align: Align) -> Double {
        guard widths.indices.contains(line) else { return 0 }
        let start = insets[line], shift = shift(width: width, align: align)
        guard quotes.isEmpty else { return start + shift }
        let free = Double(layout.indent.free(line, size.width - CGFloat(start) - CGFloat(widths[line]))), isTrailing = isRightToLeft(line) || align == .end
        if fillsWidth, isTrailing { return max(start, width - widths[line]) }
        if isRightToLeft(line) { return start + free }
        switch align {
        case .center: return start + shift + (fillsWidth ? max(0, free) : free) / 2
        case .end: return start + shift + free
        default: return start
        }
    }

    func isRightToLeft(_ line: Int) -> Bool { rightToLeft.indices.contains(line) && rightToLeft[line] }

    func rects(_ from: Int, _ to: Int, origin: (Int) -> CGPoint = { _ in .zero }) -> [CGRect] {
        rows(from, to).flatMap { line -> [CGRect] in
            let at = origin(line), y = at.y + CGFloat(baselines[line] - ascent)
            return extents(line, from, to).map { CGRect(x: at.x + CGFloat($0.lowerBound), y: y, width: CGFloat($0.upperBound - $0.lowerBound), height: CGFloat(ascent + descent)) }
        }
    }

    func line(of byte: Int) -> Int {
        (0..<lines).prefixEnd { Int(rows[$0].end) <= byte }
    }

    private func rows(_ from: Int, _ to: Int) -> Range<Int> {
        rows[line(of: from - 1)...].prefix { Int($0.start) < to }.indices
    }

    private func extents(_ line: Int, _ from: Int, _ to: Int) -> ArraySlice<LoomTextInterval> {
        let last = end(line), a = max(from, start(line)), b = min(to, last)
        guard a < b else { return [] }
        let room = Int(intervalCounts[line])
        var spans = [LoomTextInterval](repeating: LoomTextInterval(), count: max(1, room))
        let count = id == 0 ? 0 : loom_text_ranges(id, UInt32(line), UInt32(a), UInt32(b), runsRightToLeft, &spans, spans.count)
        if count == 0, room == 0 {
            let edge = !runsRightToLeft && b == last ? widths[line] : min(widths[line], 0)
            spans[0] = LoomTextInterval(lowerBound: min(0, edge), upperBound: max(0, edge))
            return spans[...]
        }
        return spans.prefix(count)
    }

    func extent(_ line: Int, _ bytes: Range<Int>) -> (left: Double, right: Double, gap: Double) {
        let extent = loom_text_extent(id, UInt32(line), UInt32(bytes.lowerBound), UInt32(bytes.upperBound))
        return (Double(extent.left), Double(extent.right), Double(extent.gap))
    }
}

public final class Typesetter: LoomHostLinkMeasurer {
    enum Truncation: Int {
        case end, middle, start, balance, clip

        init(_ value: UInt8) { self = Self(rawValue: Int(value)) ?? .end }
    }

    public struct Key: Hashable {
        var spans: [Span]
        var quotes: [Quoted] = []
        var width: Double
        var limit = 0
        var truncation = Truncation.end
        var indent = 0.0
        var indentsFromRight = false
        var lineHeight: Double?
        var base: Face?
        var editing = false
        var natural = false
        var smooth = false

        public func hash(into hasher: inout Hasher) {
            hasher.combine(width)
            hasher.combine(limit)
            hasher.combine(spans)
        }

        var unpainted: Self {
            var key = self
            key.smooth = false
            key.spans = []
            for var span in spans {
                span.ink = Ink(0, 0, 0)
                span.flags &= 1
                span.legacyStrike = false
                if let last = key.spans.last, last.shapes(like: span) {
                    key.spans[key.spans.count - 1].text += span.text
                } else {
                    key.spans.append(span)
                }
            }
            return key
        }
    }

    public struct Content {
        var spans: [Span]
        var marks: [Mark]
        var backgrounds: [LoomSpanBackground<Ink>] = []
        var quotes: [Quoted] = []
        var pictures: [(name: String, size: CGSize?)] = []
        var tint: Ink?
        var lineHeight: Double?
        var base: Face?
    }

    weak var patternOwner: Screen?
    public var palette: Palette { didSet { generation += 1; patternOwner?.painter.releaseOldPattern() } }
    private(set) var generation = 0, imageRevision = 0
    private var surface = 0
    var looks: Int { generation - surface }
    let images: Images
    private(set) var shaper = HostTextShaper()
    var hostedText: ((Value) -> HostedText?)?
    let spoilers = Spoilers()
    public var textFieldInset: CGFloat = 8
    var alignsTextFieldsByWritingDirection = false
    var measureChild: ((Element, CGSize) -> CGSize?)?
    var measureNative: ((LoomMediaSlot, CGFloat) -> CGSize?)?
    var grown: [(field: Element, untouched: Bool, end: CGFloat)] = []
    private(set) var blocks: [Key: TextBlock] = [:]
    var recorded: [TextBlock]?
    private var laidRows = [LoomLaidLine](repeating: LoomLaidLine(), count: 16)
    private(set) var layouts: [Key: TextLayout] = [:]
    package private(set) var secrets: [String: String] = [:]
    var privatePage: UInt64 = 0 { willSet { if privatePage != 0 && privatePage != newValue { loom_text_private_forget(privatePage) } } }
    private var frame = 0
    private var surfaceSession = loom_image_session()
    var needsSweep: Bool { !waiting.isEmpty || surfaceSession != loom_image_session() }
    private var waiting: [ObjectIdentifier?: (element: Element?, images: Set<String>)] = [:]

    public init(palette: Palette, images: Images) {
        (self.palette, self.images) = (palette, images)
    }

    deinit {
        if privatePage != 0 { loom_text_private_forget(privatePage) }
    }

    func sweep() {
        let session = loom_image_session()
        if surfaceSession != session {
            surfaceSession = session
            blocks.removeAll()
            generation += 1
            surface += 1
        }
        for (key, (element, names)) in waiting where !names.allSatisfy(images.loading) {
            element?.invalidateLayout()
            waiting[key] = nil
            imageRevision &+= 1
        }
        frame += 1
        guard frame % 8 == 0 else { return }
        for (key, block) in blocks where block.stamp + (block.lines > 24 ? 8 : 128) <= frame { blocks[key] = nil }
        for (key, layout) in layouts where layout.stamp + (layout.ranges.count > 24 ? 8 : 32) <= frame { layouts[key] = nil }
    }

    public func isOutdated(_ element: Element) -> Bool {
        switch element.kind {
        case .text: return ElementText.measured(element)?.isOutdated == true
        case .image, .divider: return false
        case .media: return element.style.width == nil || element.style.height == nil
        default: return Look.draws(element.kind)
        }
    }

    public func forgetShapes() -> Bool {
        blocks = blocks.filter { !$0.value.isOutdated }
        shaper = HostTextShaper()
        layouts = [:]
        return false
    }

    func setSecret(_ text: String?, for name: String) -> Bool {
        guard secrets[name] != text else { return false }
        if text == nil { privatePage = 0 }
        (secrets[name], generation) = (text, generation + 1)
        return true
    }

    func secret(_ s: ElementStyle) -> String {
        guard let text = secrets[s.secretText] else { return "" }
        let format = s.secretFormat
        return format.range(of: "%@").map { format.replacingCharacters(in: $0, with: text) } ?? text
    }

    public func block(_ key: Key) -> TextBlock {
        if let known = blocks[key] {
            keep(known)
            return known
        }
        let titles = key.quotes.map { $0.title.map { block(Key(spans: [$0], width: .infinity, limit: 1)) } }
        let made = TextBlock(key, titles: titles, layout: layout(key.unpainted, titles.map { $0?.size.width }))
        keep(made)
        if made.id != 0 { blocks[key] = made }
        return made
    }

    private func layout(_ key: Key, _ headerWidths: [CGFloat?]) -> TextLayout {
        if let known = layouts[key] { return known }
        let made = TextLayout(key, titles: headerWidths, shaper: shaper, rows: &laidRows)
        layouts[key] = made
        return made
    }

    func keep(_ block: TextBlock) {
        block.stamp = frame
        recorded?.append(block)
    }

    func line(_ text: String, _ face: Face, _ ink: Ink, width: Double = .infinity) -> TextBlock {
        block(Key(spans: [Span(text: text.isEmpty ? "\u{200b}" : text, face: face, ink: ink)], width: width, limit: 1))
    }

    func content(_ e: Element, drawing: Bool = false, ink: Ink? = nil) -> Content { text(e, drawing: drawing, ink: ink).content }

    func text(_ e: Element, drawing: Bool = false, ink: Ink? = nil) -> ElementText {
        if ink == nil, let known = e.textLayout as? ElementText, known.serves(e, generation: generation), known.content.pictures.allSatisfy(holds) {
            if drawing { spoilers.forget(e) }
            return known
        }
        let made = ElementText(e, build(e, drawing: drawing, ink: ink), generation: generation), content = made.content
        if ink == nil, e.kind == .text, e.style.secretText.isEmpty, !content.marks.contains(where: \.spoiler), content.pictures.allSatisfy(holds) { e.textLayout = made }
        return made
    }

    private func holds(_ picture: (name: String, size: CGSize?)) -> Bool {
        images.size(picture.name) == picture.size && (picture.size != nil || !images.loading(picture.name))
    }

    func content(_ e: Element, showing text: String, ink: Ink?) -> Content { build(e, drawing: true, ink: ink, showing: text) }

    private func build(_ e: Element, drawing: Bool, ink: Ink?, showing shownText: String? = nil) -> Content {
        let s = e.style
        var spec = e.effectiveFont
        if !s.counter.isEmpty, spec.monospaced != true { spec.digits = true }
        let base = ink ?? palette.ink(e.effectiveForeground, "text")
        var flags: UInt32 = 0
        if s.underline { flags |= 2 }
        if s.strikethrough { flags |= 4 }
        let face = palette.face(spec)
        let lineHeight = spec.lineHeight(pointSize: CGFloat(face.size)).map { Double($0) }
        let parsed = shownText != nil || s.markdown.isEmpty && s.spans.isNull ? nil : e.textRuns
        let shown = shownText == nil && drawing || parsed?.hasSpoiler == true ? spoilers.shown(e, parsed, drawing: drawing) : 0
        if let parsed, !parsed.isPlain, !parsed.string.isEmpty {
            var rich = content(parsed.rich, spec, base, flags, kern: Double(s.kerning), link: s.markdownLinkInk, shown: shown, for: e)
            rich.lineHeight = lineHeight
            rich.base = face
            return rich
        }
        let text = shownText ?? (s.secretText.isEmpty ? parsed?.string ?? s.rawText : "")
        let span = Span(text: text.isEmpty ? "\u{200b}" : text, face: face, flags: flags, kern: Double(s.kerning), legacyStrike: s.legacyStrike)
        return Content(spans: [span], marks: [], tint: base, lineHeight: lineHeight)
    }

    func content(_ rich: LoomRichText, _ spec: FontSpec, _ base: Ink, _ flags: UInt32, kern: Double, link: ColorRef?, shown: Double, for element: Element? = nil) -> Content {
        let units = rich.string.utf16, length = units.count
        var spans: [Span] = [], marks: [Mark] = [], backgrounds: [LoomSpanBackground<Ink>] = [], pictures: [(name: String, size: CGSize?)] = []
        var offset = 0
        var cursor = units.startIndex
        var cursorOffset = 0
        for run in rich.runs where run.location >= 0 && run.length >= 0 && run.location + run.length <= length {
            let piece: String
            if run.location == 0 && run.length == length {
                piece = rich.string
            } else {
                let start = run.location >= cursorOffset
                    ? units.index(cursor, offsetBy: run.location - cursorOffset)
                    : units.index(units.startIndex, offsetBy: run.location)
                let end = units.index(start, offsetBy: run.length)
                cursor = end
                cursorOffset = run.location + run.length
                let part = units[start..<end]
                piece = String(part) ?? String(decoding: part, as: UTF16.self)
            }
            var styled = spec
            if let style = run.style, palette.fonts[style] != nil { styled.style = style; styled.size = nil; styled.weight = nil }
            var face = palette.face(styled.applying(run) { CGFloat(palette.face($0).size) })
            if let name = run.fontName { face.family = name }
            if run.rounded { face.family = Palette.rounded }
            var span = Span(text: piece, face: face, flags: flags, ink: base, kern: run.kern ?? kern, legacyStrike: element?.style.legacyStrike == true)
            if run.italic { span.flags |= 1 }
            if run.underline { span.flags |= 2 }
            if run.strike { span.flags |= 4 }
            if let color = run.color { span.ink = palette.ink(color, "text") } else if run.link != nil { span.ink = palette.ink(link ?? .token("link"), "accent") }
            var mark = Mark(start: offset, end: offset + piece.utf8.count, link: run.link, spoiler: run.spoiler, shown: run.spoiler ? shown * shown * (3 - 2 * shown) : 1)
            if let image = run.image ?? run.emoji {
                mark.image = image
                let own = run.image.flatMap { size($0, for: element) }
                if let name = run.image { pictures.append((name, own)) }
                span.attachment = own.map { Double($0.width) } ?? shaper.width(of: piece, style: shaper.style(face, italic: run.italic, kern: span.kern))
            }
            if run.spoiler { span.ink = span.ink.faded(mark.shown) }
            if let ink = run.background.map({ palette.ink($0, "surface") }), ink.a > 0 {
                let metrics = shaper.metrics(face), range = NSRange(location: offset, length: piece.utf8.count)
                let background = LoomSpanBackground(run, range: range, color: ink.faded(mark.shown), ascent: CGFloat(metrics.ascent), descent: CGFloat(metrics.descent))
                if !spans.isEmpty { spans[spans.count - 1].gap += Double(background.textGap) }
                span.gap = Double(background.textGap)
                backgrounds.append(background)
            }
            if mark.link != nil || mark.image != nil || mark.spoiler { marks.append(mark) }
            offset += piece.utf8.count
            spans.append(span)
        }
        return Content(spans: spans, marks: marks, backgrounds: backgrounds, quotes: quoted(rich, spec), pictures: pictures)
    }

    public func block(_ e: Element, content: Content, width: CGFloat) -> TextBlock {
        block(Key(e.style, content, width: width.isFinite ? Double(width) : .infinity))
    }

    public func block(_ e: Element, width: CGFloat) -> TextBlock { block(e, text(e), width: width) }

    public func block(_ e: Element, _ text: ElementText, width: CGFloat) -> TextBlock {
        let made = text.block(width: width) { block(e, content: text.content, width: width) }
        keep(made)
        return made
    }

    package func hostedParts(_ e: Element, in area: CGRect, actions: Bool) -> [Value] {
        guard let hosted = hosted(e) else { return [] }
        func part(_ data: [Value], _ frames: [CGRect]) -> Value {
            let f = hosted.linkFrame(frames, in: e)
            return f.isNull ? .null : .list(data + [f.minX + area.minX, f.minY + area.minY, f.width, f.height].map { .double(Double($0)) })
        }
        if !actions { return hosted.links.filter { $0.frames.contains { !$0.isNull } }.map { part([.string($0.text), .string($0.target)], $0.frames) } }
        return hosted.actions.map { part([.string($0.label()), .string($0.id), $0.payload], $0.frames) }
    }

    package func hostedHit(_ e: Element, at p: CGPoint) -> [Value] {
        let hosted = hosted(e), pointed = hosted?.text(at: p, in: e), action = hosted?.hit(at: p, in: e)
        return [.bool(pointed?.isConcealed == true), pointed?.link.map { .string($0.target) } ?? .null, action.map {
            .list([.int($0.index), .string($0.id), $0.payload, .string($0.cursor)] + [$0.frame.minX, $0.frame.minY, $0.frame.width, $0.frame.height].map { .double(Double($0)) })
        } ?? .null]
    }

    func hosted(_ e: Element) -> HostedText? {
        e.kind == .text && !e.style.spans.isNull ? hostedText?(e.style.spans) : nil
    }

    public func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
        if let hosted = hosted(element) { return hosted.size }
        let text = text(element), made = block(element, text, width: maxWidth)
        if element.textLayout === text { text.measured = made } else { element.textLayout = made }
        return made.size
    }

    public func textBrokeLines(_ element: Element) -> Bool? { hosted(element).map { $0.lines > 1 } ?? ElementText.measured(element).flatMap { $0.lines > 0 && element.style.firstLineIndent == 0 ? $0.truncated || $0.lines > 1 : nil } }

    public func firstBaseline(_ element: Element) -> CGFloat? { hosted(element)?.baseline ?? ElementText.measured(element)?.baselines.first.map { CGFloat($0) } }

    func size(_ image: String, for element: Element?) -> CGSize? {
        if let size = images.size(image) { return size }
        if images.loading(image) { waiting[element.map(ObjectIdentifier.init), default: (element, [])].images.insert(image) }
        return nil
    }

    public func imageSize(_ element: Element) -> CGSize {
        let s = element.style
        if s.width == nil, s.height == nil, !s.image.isEmpty, let box = images.symbolSize(s.image, element) ?? size(s.image, for: element) {
            guard !s.checkmark.isEmpty, let mark = size(s.checkmark, for: element) else { return box }
            return CGSize(width: max(box.width, mark.width), height: max(box.height, mark.height))
        }
        let side = CGFloat(palette.face(element.effectiveFont).size)
        let w = s.width.flatMap { $0.isFinite ? $0 : nil }, h = s.height.flatMap { $0.isFinite ? $0 : nil }
        return CGSize(width: w ?? h ?? side + 4, height: h ?? w ?? side + 4)
    }

    public func mediaSize(_ element: Element, offered: CGSize) -> CGSize? { measureChild?(element, offered) }

    public func measureControl(_ element: Element, maxWidth: CGFloat) -> CGSize? { measureNative?(element.slot, maxWidth) }
}

extension Typesetter {
    public func oneLine(_ text: String, _ face: Face, _ ink: Ink = Ink(0, 0, 0), width: Double = .infinity) -> TextBlock {
        block(Key(spans: [Span(text: text, face: face, ink: ink)], width: width, limit: 1))
    }
}
