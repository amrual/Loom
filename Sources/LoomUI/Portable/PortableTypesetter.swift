import Foundation
import LoomCore

#if LOOM_PORTABLE
#if canImport(CoreText)
extension LoomCoreTextBackend {
    static func shaped(_ input: NSAttributedString) -> NSAttributedString {
        let result = NSMutableAttributedString(attributedString: input)
        input.enumerateAttribute(.foregroundColor, in: NSRange(location: 0, length: input.length)) { value, range, _ in
            guard let color = LoomColor.attribute(value) else { return }
            result.removeAttribute(.foregroundColor, range: range)
            result.addAttribute(colorKey, value: color, range: range)
        }
        return result
    }
}
#else
extension LoomCoreTextBackend {
    static func shaped(_ input: NSAttributedString) -> NSAttributedString { input }
}

extension LoomTypesetter {
    static func line(_ text: NSAttributedString) -> LoomShapedLine { line(LoomSpanStorage(text)) }
    static func line(_ text: LoomSpanStorage) -> LoomShapedLine { clusters(text).breaker().rest(at: 0) }
    static func breaker(_ text: LoomSpanStorage) -> Breaker { clusters(text).breaker() }
    static func breaker(_ text: NSAttributedString) -> Breaker { breaker(LoomSpanStorage(text)) }

    static func clusters(_ text: LoomSpanStorage) -> LoomClusterText {
        var clusters = LoomClusterText()
        let source = text.spans.count == 1 && text.spans.first?.start == 0 ? nil : text.string as NSString
        var font: LoomFont?
        text.enumerate { fields, range in
            let current = LoomFont.attribute(fields[.font]) ?? font ?? .systemFont(ofSize: 12)
            font = current
            var style = LoomClusterStyle(font: current, color: LoomCoreTextBackend.foregroundColor(fields), kern: TextEditorLines.number(fields[.kern]),
                                         strikethrough: TextEditorLines.number(fields[.strikethroughStyle]) != 0, underline: TextEditorLines.number(fields[.underlineStyle]) != 0)
            style.isToken = fields[LoomCoreTextBackend.truncationTokenKey] != nil
            style.attachment = fields[spacerKey].map(TextEditorLines.number)
            clusters.append(source?.substring(with: range) ?? text.string, style: style)
        }
        return clusters
    }
}
#endif

#endif

extension LoomCoreTextBackend {
    struct Style {
        private var fields: [NSAttributedString.Key: Any]
        private(set) var plain = true

        init(font: LoomFont) {
            fields = [.font: font]
            #if !LOOM_PORTABLE
            fields[LoomCoreTextBackend.fromContextKey] = true
            #endif
        }

        var font: LoomFont? { LoomFont.attribute(fields[.font]) }

        mutating func apply(_ key: TextKey, font: LoomFont) {
            guard key.kern != 0 || key.strike || key.underline else { return }
            plain = false
            LoomCoreTextBackend.applyDecorations(key, font: font) { fields[$0] = $1 }
        }

        mutating func setInk(_ index: Int?, color: LoomColor?) {
            plain = false
            #if !LOOM_PORTABLE
            fields.removeValue(forKey: LoomCoreTextBackend.fromContextKey)
            #endif
            fields[LoomCoreTextBackend.colorKey] = color
            fields[LoomCoreTextBackend.inkKey] = index
        }

        func label(_ text: String) -> Label {
            Label(source: LoomSpanStorage(string: text, attributes: fields))
        }

        func text(_ string: String) -> NSMutableAttributedString { NSMutableAttributedString(string: string, attributes: fields) }

        var hidden: [NSAttributedString.Key: Any] {
            var style = self
            style.setInk(nil, color: .clear)
            return style.fields
        }

        var truncationToken: LoomShapedLine {
            var token = fields
            token[LoomCoreTextBackend.truncationTokenKey] = true
            return LoomTypesetter.line(LoomSpanStorage(string: "…", attributes: token))
        }
    }
}

#if LOOM_PORTABLE
extension LoomCoreTextBackend {
    static func foregroundColor(_ fields: [NSAttributedString.Key: Any]) -> LoomColor? { LoomColor.attribute(fields[colorKey]) }

    static func wordRange(_ text: String, at index: Int) -> NSRange {
        let text = text as NSString, unit = text.rangeOfComposedCharacterSequence(at: index), paragraph = text.paragraphRange(for: unit)
        guard let word = LoomTextEdit(text.substring(with: paragraph)).doubleClicked(at: index - paragraph.location) else { return unit }
        return NSUnionRange(unit, NSRange(location: paragraph.location + word.lowerBound, length: word.count))
    }
}

extension NSMutableAttributedString {
    func applyForeground(_ color: LoomColor, in range: NSRange) {
        addAttribute(LoomCoreTextBackend.colorKey, value: color, range: range)
    }

    func useNativeColors() {}
}

extension LoomCoreTextBackend.Label {
    var containsNewline: Bool { string.rangeOfCharacter(from: .newlines) != nil }
    var isSingleParagraph: Bool { string.rangeOfCharacter(from: Self.paragraphChanges) == nil }
    var keepsDirection: Bool { string.rangeOfCharacter(from: Self.directionChanges) == nil }

    func tailBreaker(at start: Int, paragraphStart: (Int) -> Int) -> LoomTypesetter.Breaker? { nil }

    func matches(_ previous: Self, from start: Int, to end: Int) -> Bool {
        guard start < end, end < length, end < previous.length else { return false }
        let range = NSRange(location: start, length: end - start)
        return storage.attributedSubstring(from: range).isEqual(to: previous.storage.attributedSubstring(from: range))
    }
}
#endif

extension LoomCoreTextBackend.Label {
    func collectInks(_ used: inout Set<Int>, limit: Int) {
        var range = NSRange()
        while NSMaxRange(range) < length {
            if let index = source.attribute(LoomCoreTextBackend.inkKey, at: NSMaxRange(range), effectiveRange: &range) as? Int, index < limit { used.insert(index) }
        }
    }

    var decorationFlags: (strikethrough: Bool, underline: Bool) {
        func marks(_ key: NSAttributedString.Key) -> Bool {
            #if !LOOM_PORTABLE || canImport(CoreText)
            var range = NSRange()
            while NSMaxRange(range) < length {
                if storage.attribute(key, at: NSMaxRange(range), effectiveRange: &range) != nil { return true }
            }
            return false
            #else
            return source.spans.contains { $0.fields[key] != nil }
            #endif
        }
        return (marks(.strikethroughStyle), marks(.underlineStyle))
    }
}
