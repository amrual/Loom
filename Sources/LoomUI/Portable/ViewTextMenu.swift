import Foundation
import LoomCore

public struct LoomMarkdownLink: Hashable {
    public let target: String
}

public typealias LoomTextMenuPresenter = (any LoomPageView, LoomTextMenu) -> Void

public struct LoomTextMenu {
    public let event: LoomPlatformEvent, text: String, link: String?, attributedText: NSAttributedString?
    public let linkValue: Any?, linkText: String?, selectionRange: NSRange?, selectionOnly: Bool, spans: LoomRichText?

    public init(event: LoomPlatformEvent, text: String, link: String?, attributedText: NSAttributedString? = nil, linkValue: Any? = nil, linkText: String? = nil, selectionRange: NSRange? = nil, selectionOnly: Bool = false, spans: LoomRichText? = nil) {
        (self.event, self.text, self.link, self.attributedText) = (event, text, link, attributedText)
        (self.linkValue, self.linkText) = (linkValue ?? link, linkText ?? link)
        (self.selectionRange, self.selectionOnly, self.spans) = (selectionRange, selectionOnly, spans)
    }
}

public extension LoomUIContext {
    var textMenu: LoomTextMenuPresenter? {
        get { platform.textMenu } set { platform.textMenu = newValue }
    }
}

struct LoomCopiedText {
    let string: NSString, isHosted: Bool
    let attributed: (NSRange) -> NSAttributedString?
    let spans: (NSRange) -> LoomRichText?
}

extension TextKey {
    func selectedSpans(_ range: NSRange, of string: NSString) -> LoomRichText? {
        guard host == nil, !spans.isNull else { return nil }
        let rich = TextSystem.spanText(spans, markdown: markdown, boldInk: boldInk, linkWeight: linkWeight)
        return rich.string.utf8.elementsEqual((string as String).utf8) ? rich.slice(range) : nil
    }
}

#if LOOM_PORTABLE
extension LoomView {
    public var selectedTextRange: NSRange? {
        activeTextSelection.flatMap { textSelectionPermitted && $0.range.length > 0 ? $0.range : nil }
    }

    public var selectedPageText: (id: String, range: NSRange, text: String)? {
        guard let part = selectedPart, let text = LoomShownTextSelection.copy(in: part.text.string, utf16: part.range) else { return nil }
        return (part.element.style.id, part.range, text)
    }
    public var selectedText: String? { selectedPageText?.text }
    public var selectedSpans: LoomRichText? { selectedPart.flatMap { $0.text.spans($0.range) } }
    public var selectedAttributedText: NSAttributedString? { selectedPart.flatMap { attributedText(in: $0.range, of: $0.element, $0.text) } }
    public func hasTextSelection(in element: Element) -> Bool { selectedTextRange != nil && activeTextSelection?.element === element }

    func adoptTextActions(_ context: LoomUIContext?) {
        (textMenu, copyText, copyAttributedText) = (context?.textMenu, context?.copyText, context?.copyAttributedText)
    }

    func copySelectedText() -> Bool {
        guard textSelectionPermitted else { return false }
        if let hostedTextSelection { hostedTextSelection.copy(); return true }
        return selectedText.map { takesCopy($0, selectedAttributedText) } ?? false
    }

    func takesCopy(_ text: String, _ attributed: @autoclosure () -> NSAttributedString?) -> Bool {
        if let copyAttributedText, let attributed = attributed(), copyAttributedText(attributed) { return true }
        return copyText?(text) == true
    }

    func openTextMenu(_ e: Element, _ kind: LoomTextMenuKind, _ text: LoomCopiedText, link: (target: String, range: NSRange?, header: String?)?, event: LoomPlatformEvent,
                      word: (_ nativeSelection: Bool) -> NSRange?) -> Bool {
        guard let present = textMenu, textSelectionPermitted else { return false }
        let asked = selectionOnlyTextMenu?(e) == true, isParagraph = nativeParagraphText != nil
        var known: [ObjectIdentifier: [Value]] = [:]
        func value(_ range: NSRange?) -> Value { range.map { .list([.int($0.location), .int($0.length)]) } ?? .null }
        guard var menu = runtime.pageSession?.handle?.observe([
            .string("textMenu"), .string(text.string as String), .bool(kind == .anywhere), value(hasTextSelection(in: e) ? selectedTextRange : nil),
            link.map { .list([value($0.range), $0.header.map(Value.string) ?? .null]) } ?? .null, value(word(isParagraph || asked)),
            .bool(asked), .bool(isParagraph), .bool(e.style.disabled), .bool(e.style.selectable),
        ] + (runtime.pagePath(to: e, &known).map { [.list($0)] } ?? [])), let copied = menu.counts(), let styled = menu.counts(), let flags = menu.byte(), let part = menu.text(), let name = menu.text() else { return false }
        func range(_ ends: [Int]) -> NSRange? { ends.count == 2 ? NSRange(location: ends[0], length: ends[1]) : nil }
        let selection = range(copied)
        if flags & 1 != 0, let selection { setTextSelection(e, selection) }
        let attributed = range(styled).flatMap { flags & 4 == 0 || LoomShownTextSelection.copy(in: text.string, utf16: $0) == part ? attributedText(in: $0, of: e, text) : nil }
        menuEvent = event; defer { menuEvent = nil }
        present(self, LoomTextMenu(event: event, text: part, link: link?.target, attributedText: attributed, linkValue: link.map { runtime.linkValue($0.target, spans: e.style.spans) },
                                   linkText: flags & 2 != 0 ? name : nil, selectionRange: selection, selectionOnly: flags & 8 != 0, spans: selection.flatMap(text.spans)))
        return true
    }

    private func attributedText(in range: NSRange, of e: Element, _ text: LoomCopiedText) -> NSAttributedString? {
        func part(of source: NSAttributedString) -> NSAttributedString? {
            range.length > 0 && LoomTextSelectionRules.holds(range, length: source.length) ? source.attributedSubstring(from: range) : nil
        }
        if let original = originalTextForCopy?(e), original.string.utf8.elementsEqual((text.string as String).utf8) { return part(of: original) }
        if text.isHosted, let source = nativeParagraphText, text.string.isEqual(to: source.string) { return part(of: source.bridged) }
        return runtime.resolvingLinks(text.attributed(range), spans: e.style.spans)
    }
}
#endif

extension LoomRustSession {
    func linkValue(_ target: String, spans: Value) -> Any {
        libraries?.linkValue?(target) ?? (spans == .null ? LoomMarkdownLink(target: target) : target)
    }

    func resolvingLinks(_ text: NSAttributedString?, spans: Value) -> NSAttributedString? {
        guard let text, libraries?.linkValue != nil || spans == .null else { return text }
        let out = NSMutableAttributedString(attributedString: text)
        text.enumerateAttribute(.link, in: NSRange(location: 0, length: text.length)) { value, range, _ in
            guard let target = value as? String else { return }
            let value = linkValue(target, spans: spans)
            #if canImport(CoreText)
            out.addAttribute(.link, value: value, range: range)
            #else
            if value is LoomAttributeValue || value is String { out.addAttribute(.link, value: value, range: range) }
            #endif
        }
        return out
    }
}
