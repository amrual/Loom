import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

extension LoomTextEditor {
    func finishTextDrag(movedAway: Bool) {
        defer { draggedRange = nil }
        guard let range = draggedRange, movedAway, range.location >= 0, range.length >= 0, range.length <= length, range.location <= length - range.length else { return }
        _ = edit(.other, replacing: range, with: NSAttributedString(string: ""), checks: true)
    }

    func beginTextDrag(range: NSRange, event: LoomInputEvent) {
        guard !isSecret, viewport != nil else { return }
        draggedRange = range
        startDrag(range, event: event)
    }

    public func endDrag() {
        guard dropCaretIndex != nil else { return }
        dropCaretIndex = nil
        refreshSelection()
    }

    func dropAction(at point: CGPoint, offer: LoomDropOffer? = nil, fromSelf: Bool, modifiers: LoomModifierFlags = []) -> LoomTextDropAction {
        let target = index(at: point)
        if fromSelf, draggedRange.map({ let end = $0.location.addingReportingOverflow($0.length); return $0.location < 0 || $0.length < 0 || end.overflow || (target > $0.location && target < end.partialValue) }) ?? true { endDrag(); return .none }
        if dropCaretIndex != target {
            dropCaretIndex = target
            refreshSelection()
        }
        let offer = offer ?? LoomDropOffer(copy: true, move: modifiers.isDisjoint(with: [.option, .command]), generic: false)
        return fromSelf && offer.move ? .move : offer.copy ? .copy : offer.generic ? .generic : .none
    }

    func drop(_ action: LoomTextDropAction, at point: CGPoint, fromSelf: Bool, text: () -> NSAttributedString? = { nil }) -> Bool {
        endDrag()
        guard action != .none else { return false }
        unmark()
        let index = self.index(at: point), source = fromSelf ? draggedRange : nil
        if fromSelf { guard let source, source.location >= 0, source.length >= 0, source.length <= length, source.location <= length - source.length else { return false } }
        guard let inserted = source.map({ lines.text.attributedSubstring(from: $0) }) ?? text() else { return false }
        if fromSelf { draggedRange = nil }
        let moving = action == .move ? source : nil, destination = moving.map { index >= NSMaxRange($0) ? index - $0.length : index } ?? index
        let accepted = moving.map { source in
            editAsOneStep {
                guard edit(.other, replacing: source, with: NSAttributedString(string: ""), checks: true) else { return false }
                if edit(.other, replacing: NSRange(location: destination, length: 0), with: inserted, checks: true) { return true }
                _ = edit(.other, replacing: NSRange(location: source.location, length: 0), with: inserted, checks: false)
                setSelection(source, user: false)
                return false
            }
        } ?? edit(.other, replacing: NSRange(location: index, length: 0), with: inserted, checks: true)
        guard accepted else { return false }
        setSelection(NSRange(location: destination, length: inserted.length), user: true)
        takeFocus()
        return true
    }

    private func attachmentRuns(in range: NSRange) -> [InlineAttachmentRun] {
        lines.attachments(in: range).map { InlineAttachmentRun(range: $0.range, text: $0.text) }
    }

    public func plainString(in range: NSRange) -> String {
        guard !isSecret else { return "" }
        let clamped = clamp(range)
        return InlineAttachmentRun.plain(string, in: clamped, attachmentRuns(in: clamped))
    }

    func exportedText(in range: NSRange) -> NSAttributedString {
        guard !isSecret else { return NSAttributedString(string: "") }
        let text = NSMutableAttributedString(attributedString: lines.text.attributedSubstring(from: range))
        InlineAttachmentRun.replacing(attachmentRuns(in: range), from: range.location) { range, string in
            var attributes = text.attributes(at: range.location, effectiveRange: nil)
            attributes.removeValue(forKey: .attachment)
            text.replaceExactly(in: range, with: NSAttributedString(string: string, attributes: attributes))
        }
        return text
    }
}
