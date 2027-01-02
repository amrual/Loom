import CLoomBridge
import Foundation
import LoomBridge
import LoomCore
import LoomGeometry

public struct LoomEditorLineRules {
    public typealias Room = (x: CGFloat, width: CGFloat, before: CGFloat, after: CGFloat)

    let block: NSAttributedString.Key
    let rooms: [Room]

    public init(block: NSAttributedString.Key, plain: Room, first: Room, following: Room) {
        self.block = block
        rooms = [plain, first, following]
    }
}

struct TextEditorSegment {
    let row: NSRange
    let line: CGRect
    let used: CGRect
    let baseline: CGFloat
    let range: NSRange
    let bounds: CGRect
    let turned: [NSRange]

    var box: CGRect { CGRect(x: bounds.minX, y: line.minY, width: bounds.width, height: line.height) }

    init?(_ reader: inout LoomRustReader) {
        guard let row = reader.range(), let line = reader.rect(), let used = reader.rect(), let baseline = reader.double(), let range = reader.range(),
              let x = reader.double(), let width = reader.double(), let turned = reader.items(minimum: 8, { $0.range() }) else { return nil }
        (self.row, self.line, self.used, self.baseline, self.range, self.turned) = (row, line, used, CGFloat(baseline), range, turned)
        bounds = CGRect(x: CGFloat(x), y: used.minY, width: CGFloat(width), height: used.height)
    }
}

struct TextEditorPlaces {
    var caret = CGRect.zero
    var isSoftStart = false
    var stem = CGRect.zero
    var segments: [TextEditorSegment] = []
    var bands: [CGRect] = []
    var picture: LoomRustReader?
}

struct TextEditorAttachment {
    let value: AnyObject
    let text: String
    let box: InlineAttachmentBox
    let range: NSRange
}

enum TextEditorUnderline {
    case marked
    case clause
}

struct TextEditorGiven {
    struct Line {
        struct Cell {
            var range: NSRange
            var minX: CGFloat
            var maxX: CGFloat
            var isRightToLeft: Bool
        }

        var range: NSRange
        var rect: CGRect
        var used: CGRect
        var baseline: CGFloat
        var cells: [Cell]
        var carets: [(index: Int, x: CGFloat)] = []
        var turned: [NSRange] = []
    }

    var used: CGRect
    var extra: CGRect
    var lines: [Line]
    var heights: CGPoint
}

public typealias LoomEditorEmptyTexts = (paragraph: Int, code: Int, quote: Int, author: Int, caption: Int)
public typealias LoomEditorAttribute = (number: Int, indivisible: Bool, code: Bool, link: Int, next: Int, withoutLink: Int, fields: [NSAttributedString.Key: Any])

public protocol LoomEditorAttributes: AnyObject {
    func number(_ fields: [NSAttributedString.Key: Any], adding: inout [LoomEditorAttribute]) -> Int
    func release(_ numbers: [Int])
    func reset(_ empty: inout LoomEditorEmptyTexts?, adding: inout [LoomEditorAttribute])
}

class TextEditorLines {
    static let unlimited: CGFloat = 10_000_000
    static let lineBreaks = CharacterSet(charactersIn: "\n\u{B}\u{C}\r\u{85}\u{2028}\u{2029}")

    private var formatted = false
    private var attributes: LoomEditorAttributes?

    private struct Place: Hashable {
        var range: NSRange
        var upstream: Bool
    }

    let storage: NSMutableAttributedString
    var onEdit: ((_ range: NSRange, _ delta: Int, _ characters: Bool, _ attributes: Bool) -> Void)?
    var system = LoomSystem.current
    var hasFlags = false
    private var hasMarks = false
    private var markBytes = TextEditorPacket(), markCount = 0
    private(set) var editor: LoomBridgeObject?
    var session: UInt64 {
        if editor == nil { editor = try? LoomBridgeObject(loom_editor_open(0, [0], 0)) }
        return editor?.id ?? 0
    }
    private var edit: (start: Int, old: Int, new: Int)?
    private var isStale = true
    private var changesItself = false
    private var typing = (font: LoomFont.systemFont(ofSize: LoomFont.systemFontSize), plain: LoomFont.systemFont(ofSize: LoomFont.systemFontSize), paragraph: TextEditorParagraphStyle(), caret: CGFloat(1))
    private typealias Metrics = (used: CGRect, ending: CGRect, height: CGFloat, items: [(at: Int, line: CGRect, glyph: CGPoint)], underlines: [(range: NSRange, value: TextEditorUnderline)])
    private var laid: Metrics = (.null, .zero, 0, [], [])
    private var places: [Place: TextEditorPlaces] = [:]

    init(storage: NSMutableAttributedString, width: CGFloat = 0, padding: CGFloat = 0) {
        (self.storage, self.width, self.padding) = (storage, width, padding)
        if storage.length > 0 { edit = (0, 0, storage.length) }
    }

    convenience init(width: CGFloat = 0, padding: CGFloat = 0, formatted: Bool = false, attributes: LoomEditorAttributes? = nil) {
        let storage = TextEditorStorage()
        self.init(storage: storage, width: width, padding: padding)
        self.formatted = formatted
        self.attributes = attributes
        storage.onChange = { [weak self] in self?.follow($0, length: $1, characters: $2) }
    }

    var width: CGFloat { didSet { if width != oldValue { invalidate() } } }
    var padding: CGFloat { didSet { if padding != oldValue { invalidate() } } }
    var isOneLine = false { didSet { if isOneLine != oldValue { invalidate() } } }
    var rules: LoomEditorLineRules? { didSet { invalidate() } }

    func invalidate() { isStale = true }

    func type(_ typed: [NSAttributedString.Key: Any], defaults: [NSAttributedString.Key: Any], caret: CGFloat) {
        let system = LoomFont.systemFont(ofSize: LoomFont.systemFontSize), paragraph = TextEditorParagraphStyle(typed[.paragraphStyle])
        let font = LoomFont.attribute(typed[.font]) ?? system, plain = LoomFont.attribute(defaults[.font]) ?? system
        guard font != typing.font || plain != typing.plain || paragraph != typing.paragraph || caret != typing.caret else { return }
        typing = (font, plain, paragraph, caret)
        invalidate()
    }

    var typingFonts: (typed: LoomFont, plain: LoomFont) { (typing.font, typing.plain) }

    func given() -> TextEditorGiven? { nil }

    func noteEdit(_ range: NSRange, length: Int) {
        isStale = true
        guard let known = edit else { return edit = (range.location, range.length, length) }
        let start = min(known.start, range.location), end = max(known.start + known.new, NSMaxRange(range))
        edit = (start, known.old + known.start - start + end - known.start - known.new, end + length - range.length - start)
    }

    private func follow(_ range: NSRange, length: Int, characters: Bool) {
        guard !changesItself else { return }
        if characters { return edited(range, length: length) }
        noteEdit(range, length: range.length)
        onEdit?(range, 0, false, true)
    }

    private func edited(_ range: NSRange, length: Int) {
        noteEdit(range, length: length)
        if hasMarks || markCount > 0 { mark(4) { $0.range(range); $0.count(length) } }
        onEdit?(NSRange(location: range.location, length: length), length - range.length, true, true)
    }

    func replace(_ range: NSRange, with text: NSAttributedString) {
        changesItself = true
        storage.replaceExactly(in: range, with: text.storable)
        changesItself = false
        edited(range, length: text.length)
    }

    func setText(_ text: NSAttributedString) { replace(NSRange(location: 0, length: storage.length), with: text) }

    var text: NSAttributedString { storage }
    var characters: NSString { storage.mutableString }
    var whole: NSRange { NSRange(location: 0, length: storage.length) }

    private func ask(_ call: (UInt64) -> LoomBridgeAnswer) -> LoomRustReader? {
        guard let editor, let bytes = try? editor.use(call).bytes() else { return nil }
        return LoomRustReader(bytes)
    }

    func settle() {
        guard isStale else { return }
        isStale = false
        places = [:]
        let reset = !isKnownUniquelyReferenced(&editor)
        if reset {
            editor = try? LoomBridgeObject(loom_editor_open(editor?.id ?? 0, [0], 0))
            edit = (0, 0, storage.length)
        }
        let known = edit, pending = (markBytes, markCount)
        var change = known ?? (0, 0, 0)
        (edit, markBytes, markCount) = (nil, TextEditorPacket(), 0)
        let length = storage.length, end = change.start + change.new
        if change.new > 0, end < length, storage.attribute(.font, at: end, effectiveRange: nil) == nil {
            var run = NSRange()
            _ = storage.attribute(.font, at: end, longestEffectiveRange: &run, in: NSRange(location: end, length: length - end))
            (change.old, change.new) = (change.old + run.length, change.new + run.length)
        }
        let packet = self.packet(change, marks: pending, reset: reset)
        guard var reader = ask({ loom_editor_lay($0, packet.bytes, packet.bytes.count) }) else {
            (edit, markBytes, markCount) = (known, pending.0, pending.1)
            return
        }
        laid.used = (reader.some { $0.rect() } ?? nil) ?? .null
        laid.ending = reader.rect() ?? .zero
        laid.height = CGFloat(reader.double() ?? 0)
        laid.items = reader.items(minimum: 52) { reader in
            guard let at = reader.count(), let line = reader.rect(), let glyph = reader.point() else { return nil }
            return (at, line, glyph)
        } ?? []
        hasMarks = reader.flag() ?? false
        laid.underlines = reader.items(minimum: 9) { reader in
            guard let range = reader.range(), let clause = reader.flag() else { return nil }
            return (range, clause ? .clause : .marked)
        } ?? []
        if let attributes, let free = reader.items(minimum: 4, { $0.count() }) { attributes.release(free) }
    }

    private func packet(_ change: (start: Int, old: Int, new: Int), marks: (TextEditorPacket, Int), reset: Bool) -> TextEditorPacket {
        let range = NSRange(location: change.start, length: change.new)
        var fonts: [LoomFont] = [], styles: [(Int, [NSAttributedString.Key: Any], TextEditorParagraphStyle)] = []
        let attributes = reset || change.old > 0 || change.new > 0 ? self.attributes : nil
        var empty: LoomEditorEmptyTexts?, added: [LoomEditorAttribute] = [], runs: [(length: Int, style: Int)] = []
        if reset { attributes?.reset(&empty, adding: &added) }
        func index(_ font: LoomFont) -> Int {
            if let known = fonts.lastIndex(of: font) { return known }
            fonts.append(font)
            return fonts.count - 1
        }
        func look(_ fields: [NSAttributedString.Key: Any], font: LoomFont) -> Int {
            styles.append((index(font), fields, TextEditorParagraphStyle(fields[.paragraphStyle])))
            return styles.count - 1
        }
        var units = [UInt16](repeating: 0, count: range.length)
        if range.length > 0 {
            characters.getCharacters(&units, range: range)
            var last = range.location > 0 ? LoomFont.attribute(storage.attribute(.font, at: range.location - 1, effectiveRange: nil)) : nil
            storage.enumerateAttributes(in: range, options: []) { fields, part, _ in
                let font = LoomFont.attribute(fields[.font]) ?? last ?? .systemFont(ofSize: 12)
                last = font
                if let attributes {
                    var values = fields
                    values[.font] = font
                    runs.append((part.length, attributes.number(values, adding: &added)))
                } else {
                    runs.append((part.length, look(fields, font: font)))
                }
            }
        }
        let unstyled = index(LoomFont.named("Helvetica", size: 12) ?? .systemFont(ofSize: 12)), plain = index(typing.plain)
        let typed = styles.count
        styles.append((index(typing.font), [:], typing.paragraph))
        for entry in added { _ = look(entry.fields, font: LoomFont.attribute(entry.fields[.font]) ?? typing.plain) }
        let given = given()
        var packet = TextEditorPacket()
        packet.byte(attributes != nil ? 1 : formatted ? 5 : 0)
        packet.range(NSRange(location: change.start, length: change.old))
        packet.units(units)
        packet.list(fonts) { $0.font($1) }
        packet.list(styles) { packet, style in
            let (font, fields, paragraph) = style
            packet.count(font)
            packet.number(Self.number(fields[.kern]))
            packet.color(LoomTypesetter.color(fields[.foregroundColor]))
            packet.flag(Self.number(fields[.underlineStyle]) != 0)
            packet.flag(Self.number(fields[.strikethroughStyle]) != 0)
            packet.paragraph(paragraph)
            packet.some((fields[.attachment] as? TextEditorInlineItem)?.box(in: fields)) { $0.numbers($1.size.width, $1.size.height, $1.baselineOffset) }
        }
        packet.list(runs) { packet, run in
            packet.count(run.length)
            packet.count(run.style)
        }
        packet.numbers(min(width, Self.unlimited), padding)
        packet.flag(isOneLine)
        packet.count(unstyled)
        packet.some(rules) { packet, rules in
            for room in rules.rooms { packet.numbers(room.x, room.width, room.before, room.after) }
            var blocks: [NSRange] = []
            storage.enumerateAttribute(rules.block, in: whole, options: []) { value, range, _ in
                if value != nil { blocks.append(range) }
            }
            packet.list(blocks) { $0.range($1) }
        }
        packet.count(typed)
        packet.count(plain)
        packet.number(typing.caret)
        packet.some(given?.heights) { $0.point($1) }
        packet.some(given) { packet, given in
            packet.rect(given.used)
            packet.rect(given.extra)
            packet.list(given.lines) { packet, line in
                packet.range(line.range)
                packet.rect(line.rect)
                packet.rect(line.used)
                packet.number(line.baseline)
                packet.list(line.cells) { packet, cell in
                    packet.range(cell.range)
                    packet.numbers(cell.minX, cell.maxX)
                    packet.flag(cell.isRightToLeft)
                }
                packet.list(line.carets) { packet, caret in
                    packet.count(caret.index)
                    packet.number(caret.x)
                }
                packet.list(line.turned) { $0.range($1) }
            }
        }
        packet.count(marks.1)
        packet.append(marks.0)
        if attributes != nil {
            packet.some(empty) { packet, kinds in
                for number in [kinds.paragraph, kinds.code, kinds.quote, kinds.author, kinds.caption] { packet.count(number) }
            }
            packet.list(added.indices) { packet, offset in
                let entry = added[offset]
                packet.count(entry.number)
                packet.flag(entry.indivisible)
                packet.flag(entry.code)
                packet.count(entry.link)
                packet.count(entry.next)
                packet.count(entry.withoutLink)
                packet.count(typed + 1 + offset)
                packet.byte(15)
            }
            packet.flag(false)
        }
        return packet
    }

    static func number(_ value: Any?) -> CGFloat {
        if let number = value as? CGFloat { return number }
        return CGFloat((value as? NSNumber)?.doubleValue ?? 0)
    }

    private var metrics: Metrics {
        settle()
        return laid
    }

    var used: CGRect { metrics.used }
    var lastEmptyLine: CGRect { metrics.ending }
    var typedHeight: CGFloat { metrics.height }
    var underlines: [(range: NSRange, value: TextEditorUnderline)] { metrics.underlines }

    var containerSize: CGSize { CGSize(width: width > 0 ? min(used.width, width) : used.width, height: used.height) }

    func places(_ range: NSRange, upstream: Bool = false) -> TextEditorPlaces {
        settle()
        let key = Place(range: range, upstream: upstream)
        if let known = places[key] { return known }
        let found = frames(range, upstream: upstream)
        if places.count >= 32 { places = [:] }
        places[key] = found
        return found
    }

    func frames(_ range: NSRange, upstream: Bool = false, picture: (area: CGRect, scale: CGFloat, showing: NSRange?)? = nil) -> TextEditorPlaces {
        var packet = TextEditorPacket(), found = TextEditorPlaces()
        packet.range(range)
        packet.flag(upstream)
        if let picture {
            packet.rect(picture.area)
            packet.number(picture.scale)
            packet.some(picture.showing) { $0.range($1) }
        }
        if var reader = ask({ loom_editor_frames($0, packet.bytes, packet.bytes.count) }) {
            found.caret = reader.rect() ?? .zero
            found.isSoftStart = reader.flag() ?? false
            found.stem = reader.rect() ?? .zero
            found.segments = reader.items(minimum: 108) { TextEditorSegment(&$0) } ?? []
            found.bands = reader.items(minimum: 32) { $0.rect() } ?? []
            if !reader.isAtEnd { found.picture = reader }
        }
        return found
    }

    func caret(at index: Int, upstream: Bool = false) -> CGRect { places(NSRange(location: index, length: 0), upstream: upstream).caret }

    var rows: [TextEditorSegment] { places(whole).segments }

    func row(at character: Int) -> TextEditorSegment? {
        character < storage.length ? places(NSRange(location: character, length: 1)).segments.first : nil
    }

    func hit(_ point: CGPoint) -> LoomEditorHit {
        settle()
        return loom_editor_hit(session, TextEditorPacket.finite(point.x), TextEditorPacket.finite(point.y), .init()).hit
    }

    func wordEdges(around index: Int) -> NSRange? { nil }

    func target(_ name: String, from pose: LoomEditorPose, height: CGFloat? = nil) -> LoomEditorPose? {
        settle()
        let edges = name.contains("Word") ? wordEdges(around: pose.head) : nil
        let next = loom_editor_target(session, name, name.utf8.count, pose, height != nil, TextEditorPacket.finite(height ?? 0),
                                      system == .windows, system == .mac, edges?.location ?? -1, edges?.length ?? 0, .init()).pose
        return next.anchor == NSNotFound ? nil : next
    }

    func isRightToLeft(at index: Int) -> Bool { LoomWritingDirection.paragraphIsRightToLeft(storage, characters: characters, at: index) ?? false }

    func alignParagraphs(around range: NSRange, interfaceRightToLeft: Bool) {
        let length = storage.length, first = min(range.location, length)
        var location = characters.paragraphRange(for: NSRange(location: first, length: 0)).location
        let end = max(first, min(NSMaxRange(range), length) - 1)
        while location <= end, location < length {
            let paragraph = characters.paragraphRange(for: NSRange(location: location, length: 0))
            guard paragraph.length > 0 else { return }
            location = NSMaxRange(paragraph)
            let changes = LoomWritingDirection.paragraphAlignmentChanges(in: storage, paragraph: paragraph, rightToLeft: isRightToLeft(at: paragraph.location) || interfaceRightToLeft)
            guard let first = changes.first, let last = changes.last else { continue }
            changesItself = true
            for change in changes { storage.addAttribute(.paragraphStyle, value: change.value, range: change.range) }
            changesItself = false
            let changed = NSUnionRange(first.range, last.range)
            noteEdit(changed, length: changed.length)
            onEdit?(changed, 0, false, true)
        }
    }

    func aligned(_ attributes: [NSAttributedString.Key: Any], toRight: Bool) -> [NSAttributedString.Key: Any] {
        var result = attributes
        result[.paragraphStyle] = TextEditorParagraphStyle.aligned(attributes[.paragraphStyle], toRight: toRight)
        return result
    }

    func word(at index: Int) -> NSRange {
        let origin = LoomEditorPose(anchor: index, head: index, isUpstream: false, hasGoal: false, x: 0, y: 0)
        guard let word = target("selectWord:", from: origin, height: 0) else { return NSRange(location: index, length: 0) }
        return NSRange(word.anchor..<word.head)
    }

    func attachments(in range: NSRange) -> [TextEditorAttachment] {
        var found: [TextEditorAttachment] = []
        storage.enumerateAttributes(in: range, options: []) { fields, range, _ in
            guard let item = fields[.attachment] as? TextEditorInlineItem else { return }
            found.append(TextEditorAttachment(value: item, text: item.text, box: item.box(in: fields), range: range))
        }
        return found
    }

    func attachmentFrames(inset: CGFloat = 0, top: CGFloat = 0) -> [LoomTextAttachmentFrame] {
        metrics.items.compactMap { item in
            let fields = storage.attributes(at: item.at, effectiveRange: nil)
            guard let attachment = fields[.attachment] as? LoomTextInlineAttachment else { return nil }
            let frame = attachment.box(in: fields).frame(line: item.line, glyph: item.glyph, inset: inset, top: top)
            return LoomTextAttachmentFrame(attachment: attachment, range: NSRange(location: item.at, length: 1), frame: frame)
        }
    }

    private func mark(_ tag: UInt8, _ write: (inout TextEditorPacket) -> Void = { _ in }) {
        markBytes.byte(tag)
        write(&markBytes)
        markCount += 1
        invalidate()
    }

    func setInk(_ color: LoomColor?, in range: NSRange) { mark(3) { $0.range(range); $0.color(color) } }
    func underline(_ range: NSRange, _ underline: TextEditorUnderline) { mark(underline == .clause ? 2 : 1) { $0.range(range) } }
    func clearUnderlines() { mark(0) }
    func flagFrames(at origin: CGPoint) -> LoomRustReader? {
        settle()
        return ask { loom_editor_spelling_frames($0, origin.x, origin.y) }
    }
}

private extension NSAttributedString {
    var storable: NSAttributedString {
        #if canImport(Darwin)
        return self
        #else
        var copy: NSMutableAttributedString?
        enumerateAttributes(in: NSRange(location: 0, length: length), options: .longestEffectiveRangeNotRequired) { fields, range, _ in
            for (key, value) in fields where type(of: value) == CGFloat.self {
                if copy == nil { copy = NSMutableAttributedString(attributedString: self) }
                if let number = value as? CGFloat { copy?.addAttribute(key, value: Double(number), range: range) }
            }
        }
        return copy ?? self
        #endif
    }
}
