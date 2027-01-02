import CLoomBridge
import Foundation
import LoomBridge
import LoomCore

extension LoomTextEditor {
    public func mark(_ text: String, selecting selectedRange: NSRange, replacing replacementRange: NSRange) {
        guard isEditable, allowsInputChanges?() != false else { return }
        let next = loom_editor_follow(positions, .mark, replacementRange.checking, selectedRange.checking, text.utf16.count, length, -1, false)
        let range = NSRange(next.replacement)
        if next.marked.location == NSNotFound {
            if composition != nil {
                cancelComposition()
            } else if range.length > 0 {
                _ = edit(.other, replacing: range, with: NSAttributedString(string: ""), checks: true)
            }
            return
        }
        if composition == nil {
            breakUndoCoalescing()
            composition = Composition(text: attributedText, attributes: typingAttributes)
        }
        let marked = NSAttributedString(string: text, attributes: composition?.attributes ?? typingAttributes)
        mutateText { lines.replace(range, with: marked) }
        positions = next
        let clause = selection
        lines.clearUnderlines()
        lines.underline(markedRange, .marked)
        if clause.length > 0 { lines.underline(clause, .clause) }
        textDidChange()
        selectionDidChange()
    }

    public func unmark() {
        _ = commitMarkedText(forDeletion: false)
    }

    func commitMarkedText(forDeletion: Bool) -> Bool {
        guard composition != nil else { return true }
        let before = editState
        guard allowsInputChanges?() != false else { return false }
        if forDeletion, !isEditable || editState != before { return false }
        let accepted = finishComposition(forDeletion: forDeletion)
        guard composition == nil else { return false }
        discardInputMethodText()
        return accepted && (!forDeletion || isEditable)
    }

    func discardReplacedComposition() {
        guard compositionWasReplaced else { return }
        compositionWasReplaced = false
        guard composition == nil else { return }
        lines.clearUnderlines()
        discardInputMethodText()
    }

    func finishComposition(forDeletion: Bool = false) -> Bool {
        guard let original = composition else { return false }
        composition = nil
        positions = loom_editor_follow(positions, .unmark, .init(), .init(), 0, length, original.text.length, false)
        lines.clearUnderlines()
        let saved = NSRange(positions.saved)
        var removed = NSRange(positions.replacement), changed = NSRange(positions.changed)
        if positions.disjoint {
            var packet = TextEditorPacket()
            packet.byte(7)
            packet.units(original.text.string.utf16)
            packet.units(string.utf16)
            guard let bytes = try? loom_editor_lay(lines.session, packet.bytes, packet.bytes.count).bytes() else { return false }
            var reader = LoomRustReader(bytes)
            guard let old = reader.range(), let new = reader.range() else { return false }
            (removed, changed) = (old, new)
        }
        let replaced = original.text.attributedSubstring(from: removed)
        let replacement = lines.text.attributedSubstring(from: changed)
        let hasChanges = !replaced.isEqual(to: replacement)
        if hasChanges, let shouldChangeText {
            let composed = positions
            mutateText { lines.replace(changed, with: replaced) }
            positions = loom_editor_follow(positions, .select, saved.checking, .init(), 0, length, -1, false)
            let before = editState
            let accepted = shouldChangeText(removed, replacement)
            if forDeletion, composition != nil { return false }
            let hostEdited = forDeletion && characterRevision != before.revision
            guard accepted, !hostEdited, !forDeletion || selection == before.selection else {
                if composed.disjoint && !hostEdited { mutateText { lines.setText(original.text) } }
                textDidChange()
                selectionDidChange()
                return false
            }
            mutateText { lines.replace(removed, with: replacement) }
            positions = composed
        }
        let committedState = editState
        if hasChanges {
            breakUndoCoalescing()
            history.beginUndoGrouping()
            history.record(changed, replacing: removed, in: original.text, selection: saved)
            history.endUndoGrouping()
        }
        textDidChange()
        selectionDidChange()
        return editState == committedState
    }

    func cancelComposition() {
        guard let original = composition else { return }
        composition = nil
        positions = loom_editor_follow(positions, .cancel, .init(), .init(), 0, length, original.text.length, false)
        lines.clearUnderlines()
        mutateText { lines.setText(original.text) }
        textDidChange()
        selectionDidChange()
    }

    func processEdit(range: NSRange, delta: Int, characters charactersChanged: Bool, attributes: Bool, report: () -> Void = {}) {
        if charactersChanged {
            characterRevision += 1
            if ownedStorageEdits == 0 || draggedRange != nil || pendingDrag != nil { followEdit(range, delta: delta) }
        }
        if ownedStorageEdits == 0 { refreshExternalEdit() }
        if charactersChanged || attributes { alignParagraphs(around: range) }
        report()
        guard charactersChanged else { return }
        let checks = isContinuousSpellCheckingEnabled || isGrammarCheckingEnabled || lines.hasFlags
        if checks {
            lines.hasFlags = loom_checking_record(lines.session, false, true, range.checking, delta, length)
        } else if length == 0, let id = lines.editor?.id {
            lines.hasFlags = loom_checking_record(id, false, false, range.checking, delta, 0)
        }
    }

    private func followEdit(_ range: NSRange, delta: Int) {
        let none = NSRange(location: NSNotFound, length: 0)
        positions.caret = dropCaretIndex ?? -1
        positions.tracking = pendingDrag == nil ? 0 : lines.session
        positions.dragged = (draggedRange ?? none).checking
        let next = loom_editor_follow(positions, .storage, range.checking, .init(), delta, length, composition?.text.length ?? -1, ownedStorageEdits == 0)
        if draggedRange != nil {
            draggedRange = next.dragged.location == NSNotFound ? nil : NSRange(next.dragged)
            if draggedRange == nil { endDrag() }
        }
        if next.tracking == 0 { pendingDrag = nil }
        guard ownedStorageEdits == 0 else { return }
        breakUndoCoalescing()
        history.removeActions(of: self)
        positions = next
        if let original = composition {
            if markedRange.location == NSNotFound {
                composition = nil
                compositionWasReplaced = true
            } else {
                let text = NSMutableAttributedString(attributedString: original.text)
                text.replaceExactly(in: NSRange(next.replacement), with: lines.text.attributedSubstring(from: range))
                composition?.text = text
            }
        }
        if dropCaretIndex != nil { dropCaretIndex = next.caret }
    }

    private func refreshExternalEdit() {
        paintIsCurrent = false
        needsFullRedraw = true
        guard !externalRefreshPending else { return }
        externalRefreshPending = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.externalRefreshPending = false
            self.discardReplacedComposition()
            self.reportAttachmentFrames()
            self.refresh()
        }
    }

    func alignParagraphs(around range: NSRange) {
        guard alignsParagraphsByWritingDirection else { return }
        mutateText { lines.alignParagraphs(around: range, interfaceRightToLeft: interfaceRightToLeft) }
    }

    func applyInterfaceAlignment() {
        guard alignsParagraphsByWritingDirection else { return }
        typingAttributes = lines.aligned(typingAttributes, toRight: interfaceRightToLeft)
        defaultAttributes = lines.aligned(defaultAttributes, toRight: interfaceRightToLeft)
        alignParagraphs(around: NSRange(location: 0, length: length))
        refresh()
    }
}
