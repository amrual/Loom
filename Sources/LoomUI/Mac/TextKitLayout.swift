import AppKit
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

    override func writeLayout(to packet: inout TextEditorPacket) {
        manager.ensureLayout(for: container)
        let fonts = typingFonts, all = whole
        packet.flag(true)
        packet.numbers(manager.defaultLineHeight(for: fonts.typed), manager.defaultLineHeight(for: fonts.plain))
        packet.flag(true)
        if let changed, all.length > 0 {
            let start = min(max(0, changed.location - 1), all.length), end = min(all.length, NSMaxRange(changed) + 1)
            let paragraphs = characters.paragraphRange(for: NSRange(location: start, length: max(0, end - start)))
            var glyph = manager.glyphIndexForCharacter(at: min(paragraphs.location, all.length - 1))
            while glyph < manager.numberOfGlyphs {
                var glyphs = NSRange()
                let rect = manager.lineFragmentRect(forGlyphAt: glyph, effectiveRange: &glyphs)
                let range = manager.characterRange(forGlyphRange: glyphs, actualGlyphRange: nil)
                guard glyphs.length > 0, range.location < NSMaxRange(paragraphs) else { break }
                packet.flag(true)
                packet.range(range)
                packet.rect(rect)
                packet.rect(manager.lineFragmentUsedRect(forGlyphAt: glyph, effectiveRange: nil))
                let opening = attributed.attribute(.attachment, at: range.location, effectiveRange: nil) as? TextEditorInlineItem
                packet.number(manager.location(forGlyphAt: glyphs.location).y - (opening?.box.baselineOffset ?? 0))
                for index in glyphs.location..<NSMaxRange(glyphs) {
                    let unit = NSRange(location: index, length: 1)
                    let letters = manager.characterRange(forGlyphRange: unit, actualGlyphRange: nil)
                    let box = manager.boundingRect(forGlyphRange: unit, in: container)
                    packet.flag(true)
                    packet.range(letters)
                    packet.numbers(box.minX, box.maxX)
                }
                packet.flag(false)
                writeDirections(range, to: &packet)
                glyph = NSMaxRange(glyphs)
            }
        }
        changed = nil
        packet.flag(false)
        packet.rect(manager.usedRect(for: container))
        packet.rect(manager.extraLineFragmentRect)
    }

    private func writeDirections(_ range: NSRange, to packet: inout TextEditorPacket) {
        let text = attributed.string as NSString
        var shown = range
        while shown.length > 0, Unicode.Scalar(text.character(at: NSMaxRange(shown) - 1)).map(Self.lineBreaks.contains) == true { shown.length -= 1 }
        guard shown.length > 0, text.substring(with: shown).unicodeScalars.contains(where: LoomTextDirection.belongsToRightToLeftScript) else {
            packet.flag(false)
            return
        }
        let content = NSMutableAttributedString(attributedString: attributed.attributedSubstring(from: shown)), style = NSMutableParagraphStyle()
        style.baseWritingDirection = LoomWritingDirection.paragraphIsRightToLeft(attributed, at: shown.location) == true ? .rightToLeft : .leftToRight
        content.addAttribute(.paragraphStyle, value: style, range: NSRange(location: 0, length: content.length))
        let laid = LoomTypesetter.line(content)
        packet.flag(true)
        packet.list(0...shown.length) { $0.number(laid.caret(at: $1).primary) }
        packet.list(laid.directionRuns) { packet, run in
            packet.range(run.range)
            packet.flag(run.isRightToLeft)
        }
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
