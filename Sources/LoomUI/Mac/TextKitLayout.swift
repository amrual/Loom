import AppKit
import CLoomBridge
import LoomCore

final class TextKitLayout: TextEditorLines {
    private final class Manager: NSLayoutManager {
        weak var lines: TextKitLayout?

        override func processEditing(for textStorage: NSTextStorage, edited editMask: NSTextStorageEditActions, range newCharRange: NSRange, changeInLength delta: Int, invalidatedRange: NSRange) {
            lines?.follow(newCharRange, delta: delta, invalidated: invalidatedRange)
            super.processEditing(for: textStorage, edited: editMask, range: newCharRange, changeInLength: delta, invalidatedRange: invalidatedRange)
            lines?.forget(NSUnionRange(newCharRange, invalidatedRange))
        }

        override func invalidateLayout(forCharacterRange range: NSRange, actualCharacterRange actual: NSRangePointer?) {
            super.invalidateLayout(forCharacterRange: range, actualCharacterRange: actual)
            lines?.forget(range)
        }

        override func textContainerChangedGeometry(_ container: NSTextContainer) {
            super.textContainerChangedGeometry(container)
            lines?.forgetAll()
        }
    }

    let attributed: NSTextStorage
    let manager: NSLayoutManager
    let container: NSTextContainer
    private var changed: NSRange?

    init(_ container: NSTextContainer?) {
        let manager = Manager(), storage = NSTextStorage()
        self.container = container ?? NSTextContainer(size: CGSize(width: 0, height: CGFloat.greatestFiniteMagnitude))
        (self.manager, attributed) = (manager, storage)
        if container == nil {
            self.container.lineFragmentPadding = 0
            self.container.widthTracksTextView = false
        }
        super.init(storage: storage)
        manager.addTextContainer(self.container)
        storage.addLayoutManager(manager)
        manager.lines = self
    }

    private func follow(_ range: NSRange, delta: Int, invalidated: NSRange) {
        noteEdit(NSRange(location: range.location, length: range.length - delta), length: range.length)
        if let known = changed {
            let end = NSMaxRange(known) > range.location ? max(range.location, NSMaxRange(known) + delta) : NSMaxRange(known)
            changed = NSRange(min(known.location, end)..<end)
        }
        forget(NSUnionRange(range, invalidated))
    }

    private func forget(_ range: NSRange) {
        changed = changed.map { NSUnionRange($0, range) } ?? range
        invalidate()
    }

    private func forgetAll() { forget(whole) }

    override func replace(_ range: NSRange, with text: NSAttributedString) { attributed.replaceCharacters(in: range, with: text) }
    override func setText(_ text: NSAttributedString) { attributed.setAttributedString(text) }

    override var width: CGFloat {
        get { container.size.width }
        set { container.size = CGSize(width: newValue, height: CGFloat.greatestFiniteMagnitude) }
    }

    override var padding: CGFloat {
        get { container.lineFragmentPadding }
        set { container.lineFragmentPadding = newValue }
    }

    override func given() -> TextEditorGiven? {
        manager.ensureLayout(for: container)
        let fonts = typingFonts, all = whole
        let heights = CGPoint(x: manager.defaultLineHeight(for: fonts.typed), y: manager.defaultLineHeight(for: fonts.plain))
        var lines: [TextEditorGiven.Line] = []
        if let changed, all.length > 0 {
            let start = min(max(0, changed.location - 1), all.length), end = min(all.length, NSMaxRange(changed) + 1)
            let paragraphs = characters.paragraphRange(for: NSRange(location: start, length: max(0, end - start)))
            var glyph = manager.glyphIndexForCharacter(at: min(paragraphs.location, all.length - 1))
            while glyph < manager.numberOfGlyphs {
                var glyphs = NSRange(location: 0, length: 0)
                let rect = manager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: &glyphs)
                let range = manager.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
                guard glyphs.length > 0, range.location < NSMaxRange(paragraphs) else { break }
                lines.append(line(range, glyphs, rect: rect, used: manager.lineFragmentUsedRect(forGlyphAt: glyph, effectiveRange: nil)))
                glyph = NSMaxRange(glyphs)
            }
        }
        changed = nil
        return TextEditorGiven(used: manager.usedRect(for: container), extra: manager.extraLineFragmentRect, lines: lines, heights: heights)
    }

    private func line(_ range: NSRange, _ glyphs: NSRange, rect: CGRect, used: CGRect) -> TextEditorGiven.Line {
        var cells: [TextEditorGiven.Line.Cell] = []
        for glyph in glyphs.location..<NSMaxRange(glyphs) {
            let letters = manager.characterRange(forGlyphRange: NSRange(location: glyph, length: 1), actualGlyphRange: nil)
            let box = manager.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: container)
            if let last = cells.last, NSIntersectionRange(last.range, letters).length > 0 {
                cells[cells.count - 1].range = NSUnionRange(last.range, letters)
                cells[cells.count - 1].minX = min(last.minX, box.minX)
                cells[cells.count - 1].maxX = max(last.maxX, box.maxX)
            } else {
                cells.append(.init(range: letters, minX: box.minX, maxX: box.maxX, isRightToLeft: false))
            }
        }
        let opening = attributed.attribute(.attachment, at: range.location, effectiveRange: nil) as? TextEditorInlineItem
        let baseline = manager.location(forGlyphAt: glyphs.location).y - (opening?.box.baselineOffset ?? 0)
        var line = TextEditorGiven.Line(range: range, rect: rect, used: used, baseline: baseline, cells: cells)
        line.turn(in: attributed, origin: used.minX)
        return line
    }

    override func alignParagraphs(around range: NSRange, interfaceRightToLeft: Bool) {
        LoomWritingDirection.alignParagraphs(attributed, around: range, interfaceRightToLeft: interfaceRightToLeft)
    }

    override func word(at index: Int) -> NSRange { attributed.doubleClick(at: index) }

    override func wordEdges(around index: Int) -> NSRange? {
        let start = index == 0 ? 0 : attributed.nextWord(from: index, forward: false), end = index == storage.length ? index : attributed.nextWord(from: index, forward: true)
        return NSRange(min(start, index)..<max(end, index))
    }

    override func underline(_ range: NSRange, _ underline: TextEditorUnderline) {
        let style: NSUnderlineStyle = underline == .clause ? .thick : .single
        manager.addTemporaryAttribute(.underlineStyle, value: style.rawValue, forCharacterRange: range)
    }

    override func clearUnderlines() { manager.removeTemporaryAttribute(.underlineStyle, forCharacterRange: whole) }
}

private extension TextEditorGiven.Line {
    mutating func turn(in storage: NSTextStorage, origin: CGFloat) {
        let text = storage.string as NSString
        var shown = range
        while shown.length > 0, Unicode.Scalar(text.character(at: NSMaxRange(shown) - 1)).map(TextEditorLines.lineBreaks.contains) == true { shown.length -= 1 }
        guard shown.length > 0, text.substring(with: shown).unicodeScalars.contains(where: LoomTextDirection.belongsToRightToLeftScript) else { return }
        let content = NSMutableAttributedString(attributedString: storage.attributedSubstring(from: shown)), style = NSMutableParagraphStyle()
        style.baseWritingDirection = LoomWritingDirection.paragraphIsRightToLeft(storage, at: shown.location) == true ? .rightToLeft : .leftToRight
        content.addAttribute(.paragraphStyle, value: style, range: NSRange(location: 0, length: content.length))
        let laid = LoomTypesetter.line(content)
        turned = laid.directionRuns.filter(\.isRightToLeft).map { NSRange(location: shown.location + $0.range.location, length: $0.range.length) }
        carets = (0...shown.length).map { (shown.location + $0, origin + laid.caret(at: $0).primary) }
        for index in cells.indices { cells[index].isRightToLeft = turned.contains { NSLocationInRange(cells[index].range.location, $0) } }
        cells.sort { ($0.minX, $0.maxX) < ($1.minX, $1.maxX) }
    }
}

final class TextKitCaretLine: TextEditorLines {
    private var line: TextEditorGiven.Line?
    let isRightToLeft: Bool

    init?(_ storage: NSTextStorage, _ range: NSRange) {
        let shown = NSTextStorage(attributedString: storage.attributedSubstring(from: range))
        var line = TextEditorGiven.Line(range: NSRange(location: 0, length: range.length), rect: .zero, used: .zero, baseline: 0, cells: [])
        line.turn(in: shown, origin: 0)
        guard !line.carets.isEmpty else { return nil }
        let places = line.carets.map(\.x), end = places.max() ?? 0, turned = line.turned
        line.rect = CGRect(x: 0, y: 0, width: end, height: 1)
        line.used = line.rect
        line.cells = (0..<range.length).map { index in
            let edges = [places[index], places[min(index + 1, places.count - 1)]]
            return .init(range: NSRange(location: index, length: 1), minX: edges.min() ?? 0, maxX: edges.max() ?? 0, isRightToLeft: turned.contains { NSLocationInRange(index, $0) })
        }.sorted { $0.minX < $1.minX }
        self.line = line
        isRightToLeft = LoomWritingDirection.paragraphIsRightToLeft(shown, at: 0) ?? false
        super.init(storage: shown)
    }

    override func given() -> TextEditorGiven? {
        line.map { TextEditorGiven(used: $0.used, extra: .zero, lines: [$0], heights: CGPoint(x: 1, y: 1)) }
    }

    func neighbor(of index: Int, right: Bool) -> Int? {
        let origin = LoomEditorPose(anchor: index, head: index, isUpstream: false, hasGoal: false, x: 0, y: 0)
        guard let pose = target(right ? "moveRight:" : "moveLeft:", from: origin, height: 0), pose.head != index else { return nil }
        return pose.head
    }
}

extension LoomWritingDirection {
    public static func paragraphIsRightToLeft(_ textStorage: NSTextStorage, at index: Int) -> Bool? {
        paragraphIsRightToLeft(textStorage as NSAttributedString, at: index)
    }

    public static func alignParagraphs(_ textStorage: NSTextStorage, around editedRange: NSRange, interfaceRightToLeft: Bool = false) {
        let string = textStorage.string as NSString
        guard string.length > 0 else { return }
        let location = min(editedRange.location, string.length)
        let paragraphs = string.paragraphRange(for: NSRange(location: location, length: min(editedRange.length, string.length - location)))
        string.enumerateSubstrings(in: paragraphs, options: [.byParagraphs, .substringNotRequired]) { _, contents, enclosing, _ in
            guard enclosing.length > 0 else { return }
            let style = enclosing.location < textStorage.length ? textStorage.attribute(.paragraphStyle, at: enclosing.location, effectiveRange: nil) : nil
            let rightToLeft = isRightToLeft(string.substring(with: contents), style: TextEditorParagraphStyle(style))
            for change in paragraphAlignmentChanges(in: textStorage, paragraph: enclosing, rightToLeft: rightToLeft || interfaceRightToLeft) {
                textStorage.addAttribute(.paragraphStyle, value: change.value, range: change.range)
            }
        }
    }
}
