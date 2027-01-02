import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

public class LoomTextEditor: NSObject {

    struct Composition {
        var text: NSAttributedString
        let attributes: [NSAttributedString.Key: Any]
    }

    public struct TextCheckingMenuTitles {
        public var noGuesses = "No Guesses Found"
        public var ignoreSpelling = "Ignore Spelling"
        public var learnSpelling = "Learn Spelling"
    }

    public private(set) weak var view: (any LoomPageView)?
    public var keyHandler: ((LoomPlatformEvent) -> Bool)?
    public var typingAttributes: [NSAttributedString.Key: Any] { didSet { typeLines() } }
    public var defaultAttributes: [NSAttributedString.Key: Any] { didSet { typeLines() } }
    public var textInset = CGSize.zero { didSet { layout() } }
    package internal(set) var isSecret = false
    public var isEditable = true { didSet { restartBlink(); refresh() } }
    public var allowsRichPaste = false
    public var caretWidth: CGFloat = 1 { didSet { typeLines(); refresh() } }
    public var caretBlinkInterval: TimeInterval = 0.5 { didSet { restartBlink(); publishPaint() } }

    public var shouldChangeText: ((NSRange, NSAttributedString) -> Bool)?
    public var onTextChange: (() -> Void)?
    public var onTextCheckingSettingsChange: (() -> Void)?
    public var isContinuousSpellCheckingEnabled = false { didSet { textCheckingSettingsChanged() } }
    public var isGrammarCheckingEnabled = false { didSet { textCheckingSettingsChanged() } }
    public var isAutomaticSpellingCorrectionEnabled: Bool { didSet { textCheckingSettingsChanged() } }
    public var isAutomaticQuoteSubstitutionEnabled: Bool { didSet { textCheckingSettingsChanged() } }
    public var isAutomaticDashSubstitutionEnabled: Bool { didSet { textCheckingSettingsChanged() } }
    public var isAutomaticTextReplacementEnabled: Bool { didSet { textCheckingSettingsChanged() } }
    public var smartInsertDeleteEnabled = true { didSet { onTextCheckingSettingsChange?() } }
    public var isAutomaticLinkDetectionEnabled = false { didSet { onTextCheckingSettingsChange?() } }
    public var isAutomaticDataDetectionEnabled = false { didSet { onTextCheckingSettingsChange?() } }
    public var textCheckingMenuTitles = TextCheckingMenuTitles()
    public var onSelectionChange: (() -> Void)?
    public var selectionFilter: ((_ proposed: NSRange, _ current: NSRange) -> NSRange)?
    public var insertionHandler: ((String, () -> Void) -> Void)?
    public var allowsInputChanges: (() -> Bool)?
    public var onFocusChange: ((Bool) -> Void)?
    public var revealHandler: ((CGRect) -> Bool)?
    public var onAttachmentFrames: (([LoomTextAttachmentFrame]) -> Void)?
    public var textContainerTracksViewWidth = true { didSet { layout() } }
    public var scrollsWithinBounds = false { didSet { scroll(.reset) } }
    public internal(set) var scrollOffset: CGFloat = 0
    public var scrollBounceDuration: TimeInterval = 0.3
    public var onScrollOffsetChange: ((CGFloat) -> Void)?
    public var alignsParagraphsByWritingDirection = false { didSet { applyInterfaceAlignment() } }
    public var interfaceRightToLeft = false { didSet { if interfaceRightToLeft != oldValue { applyInterfaceAlignment() } } }
    public var allowsHistoryChanges: (() -> Bool)?
    public var onHistoryApplied: (() -> Void)?

    public var markedRange: NSRange { NSRange(positions.marked) }
    var positions = LoomEditorPositions()

    let lines: TextEditorLines
    let historyIdentity = NSObject()
    let history: TextEditorHistory
    var sharedHistories = LoomWeakSet<TextEditorUndoStack>()
    var anchor: Int { positions.pose.anchor }
    var head: Int { positions.pose.head }
    var hasOpenGroup: Bool { positions.run.typing || positions.run.deleting }
    var composition: Composition?
    var focused = false
    var isInKeyWindow = true {
        didSet {
            guard isInKeyWindow != oldValue else { return }
            restartBlink()
            publishPaint()
        }
    }
    var label: String?
    var groupsEdits = false
    var paintIsCurrent = false
    var needsFullRedraw = true
    var paintedArea = CGRect.null
    var invalidatedArea: CGRect?
    var dropCaretIndex: Int?
    var pendingDrag: LoomInputEvent?
    var draggedRange: NSRange?
    var ownedStorageEdits = 0
    var characterRevision = 0
    var externalRefreshPending = false
    var reportedAttachmentFrames: [LoomTextAttachmentFrame] = []
    var bounceTimer: Timer?

    init(_ lines: TextEditorLines, history: TextEditorHistory, attributes: [NSAttributedString.Key: Any], substitutions: LoomTextCheckingSession.SubstitutionKinds = []) {
        positions.marked.location = NSNotFound
        self.lines = lines
        self.history = history
        defaultAttributes = attributes
        typingAttributes = attributes
        isAutomaticSpellingCorrectionEnabled = substitutions.contains(.correction)
        isAutomaticQuoteSubstitutionEnabled = substitutions.contains(.quote)
        isAutomaticDashSubstitutionEnabled = substitutions.contains(.dash)
        isAutomaticTextReplacementEnabled = substitutions.contains(.replacement)
        super.init()
        history.editor = self
        typeLines()
    }

    private func typeLines() { lines.type(typingAttributes, defaults: defaultAttributes, caret: caretWidth) }

    deinit {
        bounceTimer?.invalidate()
        history.removeActions(of: self)
        breakUndoCoalescing()
        for stack in sharedHistories.live { stack.removeActions(of: self) }
    }

    public func handleKey(_ event: LoomPlatformEvent) -> Bool { keyHandler?(event) ?? false }

    public func attach(to view: any LoomPageView) {
        self.view = view
        if let input = self as? LoomDocumentTextInput { view.documentTextInput = input }
        view.onHostPrimaryPointer = { [weak self] event, point in self?.routePointer(event, at: point) ?? false }
        view.onKeyboardFocus = { [weak self] in self?.setFocused($0) }
        view.onHostLayout = { [weak self] in self?.layout() }
        view.onHostScrollWheel = { [weak self] in self?.handleScrollWheel($0) ?? false }
        focused = view.window?.focusTarget === view
        didAttach(to: view)
        layout()
    }

    public func detach() {
        guard let view else { return }
        unmark()
        if let input = self as? LoomDocumentTextInput, view.documentTextInput === input { view.documentTextInput = nil }
        view.onHostPrimaryPointer = nil
        view.onKeyboardFocus = nil
        view.onHostLayout = nil
        view.onHostScrollWheel = nil
        self.view = nil
        if bounceTimer != nil { scroll(.stop) }
        setFocused(false)
        didDetach(from: view)
    }

    func restartBlink() {}

    func startTimer(interval: TimeInterval, _ step: @escaping (LoomTextEditor) -> Void) -> Timer {
        let timer = Timer(fire: Date(timeIntervalSinceNow: interval), interval: interval, repeats: true) { [weak self] _ in
            if let self { step(self) }
        }
        RunLoop.main.add(timer, forMode: .common)
        return timer
    }

    var viewport: CGSize? { view?.bounds.size }
    var isSpeaking: Bool { false }
    var canPaste: Bool { false }
    func didAttach(to _: any LoomPageView) {}
    func didDetach(from _: any LoomPageView) {}
    func visibilityChanged() {
        restartBlink()
        publishPaint()
    }
    func routePointer(_ event: LoomInputEvent, at point: CGPoint) -> Bool { press(event, at: point) }
    func location(of event: LoomInputEvent) -> CGPoint { view?.convert(event.locationInWindow, from: nil) ?? event.locationInWindow }
    func isVisible(_ point: CGPoint) -> Bool { view?.visibleRect.contains(point) == true }
    func takeFocus() {
        guard let view, view.window?.focusTarget !== view else { return }
        _ = view.window?.makeFirstResponder(view)
    }
    func inputMethodTakes(_ event: LoomInputEvent) -> Bool { false }
    func discardInputMethodText() {}
    func scrollEnclosingView(toward event: LoomInputEvent) {}
    func revealInEnclosingView(_ rect: CGRect) {}
    func startDrag(_ range: NSRange, event: LoomInputEvent) {}
    func writeCopy(_ text: NSAttributedString) -> Bool { false }
    func pasteIsHandled() -> Bool { false }
    func pastedText(rich: Bool) -> NSAttributedString? { nil }
    func checkingResults(in range: NSRange, spelling: Bool, grammar: Bool, typingAt caret: Int?) -> [LoomTextCheckingSession.CheckResult] { [] }
    func substitutions(_ kinds: LoomTextCheckingSession.SubstitutionKinds, in range: NSRange) -> [LoomTextCheckingSession.SubstitutionCandidate] { [] }
    func correctTypedWord(after typed: String) {}
    func askSpeller<Answer>(isPending _: (Answer) -> Bool, _ call: (UInt64) -> Answer) -> Answer { call(0) }
    func waitForSpeller(_ pending: Bool) {}
    func showMisspelling(_ word: String) {}
    func performHostAction(_ name: String, sender: Any?) -> Bool { false }
    func announceTextChange() {}
    func announceSelectionChange() {}
    public func followBottom(from offset: CGFloat, curve: LoomCurve) {
        if selection == NSRange(location: length, length: 0) { slideCaret(offset, curve) }
    }
    func slideCaret(_ offset: CGFloat, _ curve: LoomCurve) {}
    func display(_ base: [TextEditorPaint]?, caret: [TextEditorPaint], invalidating area: CGRect?) {}

    public var attributedText: NSAttributedString { NSAttributedString(attributedString: lines.text) }

    public var string: String { lines.text.string }

    var characters: NSString { lines.text.string as NSString }
    var length: Int { lines.text.length }

    public var selection: NSRange { NSRange(positions.selection) }

    public var contentSize: CGSize {
        let used = lines.used
        let height = max(used.maxY, lines.typedHeight)
        return CGSize(width: used.maxX + textInset.width * 2, height: ceil(height + textInset.height * 2))
    }

    public func setAttributedText(_ text: NSAttributedString, undoable: Bool = false) {
        unmark()
        if undoable {
            _ = edit(.other, replacing: NSRange(location: 0, length: length), with: text, checks: false)
            return
        }
        breakUndoCoalescing()
        history.removeAllActions()
        mutateText { lines.setText(text) }
        setSelection(NSRange(location: length, length: 0), user: false)
        updateTypingAttributes()
        textDidChange()
        refresh()
    }

    @discardableResult
    public func replace(_ range: NSRange, with text: NSAttributedString) -> Bool {
        unmark()
        return edit(.other, replacing: clamp(range), with: text, checks: true)
    }

    public func layout() {
        guard let viewport else { return }
        let width = max(0, viewport.width - textInset.width * 2)
        if textContainerTracksViewWidth, lines.width != width { lines.width = width }
        scroll(.resize)
        reportAttachmentFrames()
        refresh()
    }

    public func insert(_ text: String, replacing replacementRange: NSRange) {
        guard isEditable, allowsInputChanges?() != false else { return }
        guard let insertionHandler else { return performInsert(text, replacing: replacementRange) }
        insertionHandler(text) { self.performInsert(text, replacing: replacementRange) }
    }

    func performInsert(_ text: String, replacing replacementRange: NSRange) {
        let typed = NSAttributedString(string: text, attributes: composition?.attributes ?? typingAttributes)
        let next = loom_editor_follow(positions, .insert, replacementRange.checking, .init(), typed.length, length, -1, false)
        let range = NSRange(next.replacement)
        if next.input == .commit {
            mutateText { lines.replace(range, with: typed) }
            positions = next
            selectionDidChange()
            _ = finishComposition()
            return
        }
        guard next.input == .typing else { return }
        if edit(.typing, replacing: range, with: typed, checks: true) { substituteAfterTyping(typed.string) }
    }

    public func substring(in proposedRange: NSRange) -> (text: NSAttributedString, range: NSRange)? {
        guard !isSecret, proposedRange.location != NSNotFound, proposedRange.location <= length else { return nil }
        let range = clamp(proposedRange)
        return (lines.text.attributedSubstring(from: range), range)
    }

    public var accessibility: LoomEditorAccessibility {
        if isSecret { return LoomEditorAccessibility(label: label, placeholder: nil, value: "", selection: NSRange(), selectedText: "", lines: []) }
        let range = selection, turned = lines.rows.flatMap(\.turned), lines = accessibilityLines()
        return LoomEditorAccessibility(label: label, placeholder: nil, value: string, selection: range, selectedText: characters.substring(with: range), lines: lines,
                                       caret: head, caretIsUpstream: caretIsUpstream, rightToLeft: turned)
    }

    public func setAccessibilityLabel(_ label: String?) {
        self.label = label
    }

    public func accessibilitySelect(_ range: NSRange) {
        select(range)
    }

    func validation(_ name: String) -> (allowed: Bool?, toggle: Bool?) {
        let query = LoomEditorQuery(request: .command, editable: isEditable, secure: isSecret, rich: allowsRichPaste, length: length, owner: 0)
        let target = loom_editor_target(0, name, name.utf8.count, positions.pose, false, 0, false, false, -1, 0, query)
        switch target.permission {
        case .deny: return (false, nil)
        case .allow: return (true, Self.checkingSetting(target.checking).map { self[keyPath: $0] })
        case .paste: return (canPaste, nil)
        case .undo: return (history.canUndo, nil)
        case .redo: return (history.canRedo, nil)
        case .speaking: return (isSpeaking, nil)
        default: return (nil, nil)
        }
    }

    func performAction(_ name: String, sender: Any?) -> Bool {
        let query = LoomEditorQuery(request: .command, editable: isEditable, secure: isSecret, rich: allowsRichPaste, length: length, owner: 0)
        let target = loom_editor_target(0, name, name.utf8.count, positions.pose, false, 0, false, false, -1, 0, query)
        let action = target.command
        switch action {
        case .consume: return true
        case .move:
            unmark()
            if let pose = movement(for: name) { move(to: pose) }
        case .selectAll: select(NSRange(location: 0, length: length))
        case .copy: return copySelection()
        case .paste, .pasteRich: return paste(rich: action == .pasteRich)
        case .undo, .redo:
            guard isEditable else { return false }
            unmark()
            breakUndoCoalescing()
            guard action == .undo ? history.canUndo : history.canRedo else { return false }
            if action == .undo { history.undo() } else { history.redo() }
        case .newline, .tab:
            insert(action == .newline ? "\n" : "\t", replacing: NSRange(location: NSNotFound, length: 0))
        case .cut, .delete, .erase: return delete(name, action)
        case .upper, .lower, .capitalize: return changeCase(action)
        case .replaceQuotes: return replaceInSelection(.quote)
        case .replaceDashes: return replaceInSelection(.dash)
        case .replaceText: return replaceInSelection(.replacement)
        default:
            if target.checking == .check { return selectNextMisspelling() }
            guard let key = Self.checkingSetting(target.checking) else { return performHostAction(name, sender: sender) }
            self[keyPath: key].toggle()
        }
        return true
    }


    func updateTypingAttributes() {
        guard length > 0 else {
            typingAttributes = defaultAttributes
            return
        }
        var attributes = lines.text.attributes(at: min(max(0, selection.location - 1), length - 1), effectiveRange: nil)
        attributes.removeValue(forKey: .attachment)
        typingAttributes = attributes
    }

    private func delete(_ name: String, _ action: LoomEditorCommand) -> Bool {
        let selectionOnly = action != .erase, wasMarked = composition != nil
        guard isEditable else { return !selectionOnly }
        guard commitMarkedText(forDeletion: true) else { return true }
        var range = selection
        if range.length == 0 {
            guard !selectionOnly else { return wasMarked }
            guard let erased = lines.target(name, from: positions.pose), erased.head > erased.anchor else { return true }
            range = NSRange(erased.anchor..<erased.head)
        }
        let before = editState, empty = NSAttributedString(string: "")
        guard shouldChangeText?(range, empty) != false, isEditable, editState == before else { return true }
        if action == .cut, !copySelection() { return false }
        _ = edit(selectionOnly ? .other : .deleting, replacing: range, with: empty, checks: false)
        return true
    }

    func edit(_ kind: LoomEditorOp, replacing range: NSRange, with text: NSAttributedString, checks: Bool) -> Bool {
        guard isEditable else { return false }
        if checks, let shouldChangeText, !shouldChangeText(range, text) { return false }
        let next = loom_editor_follow(positions, kind, range.checking, .init(), text.length, length, -1, false)
        if !groupsEdits, next.begin {
            breakUndoCoalescing()
            history.beginUndoGrouping()
        }
        change(range, to: text)
        positions = next
        if !groupsEdits, next.finish { history.endUndoGrouping() }
        if kind == .other { updateTypingAttributes() }
        textDidChange()
        selectionDidChange()
        return true
    }

    func replace(_ range: NSRange, keepingStyleIn string: String) -> Bool {
        let attributes = lines.text.attributes(at: min(range.location, length - 1), effectiveRange: nil)
        return edit(.other, replacing: range, with: NSAttributedString(string: string, attributes: attributes), checks: true)
    }

    private func change(_ range: NSRange, to text: NSAttributedString) {
        history.record(NSRange(location: range.location, length: text.length), replacing: range, in: lines.text, selection: selection)
        mutateText { lines.replace(range, with: text) }
    }

    func applyHistory(range: NSRange, text: NSAttributedString, selection: NSRange) {
        change(range, to: text)
        positions = loom_editor_follow(positions, .select, selection.checking, .init(), 0, length, -1, false)
        updateTypingAttributes()
        textDidChange()
        selectionDidChange()
    }

    public func breakUndoCoalescing() {
        guard hasOpenGroup else { return }
        positions = loom_editor_follow(positions, .break, .init(), .init(), 0, length, -1, false)
        if history.groupingLevel > 0 { history.endUndoGrouping() }
    }

    func editAsOneStep(_ body: () -> Bool) -> Bool {
        breakUndoCoalescing()
        history.beginUndoGrouping()
        groupsEdits = true
        let result = body()
        groupsEdits = false
        history.endUndoGrouping()
        return result
    }

    private func copySelection() -> Bool { selection.length > 0 && writeCopy(exportedText(in: selection)) }

    func paste(rich: Bool) -> Bool {
        guard isEditable else { return false }
        unmark()
        if pasteIsHandled() { return true }
        return pastedText(rich: rich).map { insertPasted($0) } ?? false
    }

    func insertPasted(_ text: NSAttributedString) -> Bool {
        guard isEditable else { return false }
        unmark()
        return edit(.other, replacing: selection, with: text, checks: true)
    }

    func clamp(_ range: NSRange) -> NSRange {
        NSRange(loom_editor_follow(positions, .clamp, range.checking, .init(), 0, length, -1, false).replacement)
    }

    func mutateText(_ body: () -> Void) {
        ownedStorageEdits += 1
        body()
        ownedStorageEdits -= 1
    }

    var editState: (revision: Int, selection: NSRange) {
        (characterRevision, selection)
    }

    func textDidChange() {
        needsFullRedraw = true
        paintIsCurrent = false
        checkPendingText()
        scroll(.resize)
        reportAttachmentFrames()
        onTextChange?()
        announceTextChange()
    }

    func selectionDidChange() {
        if recheckSkippedWord() { needsFullRedraw = true }
        restartBlink()
        refreshSelection()
        onSelectionChange?()
        guard viewport != nil else { return }
        announceSelectionChange()
        if focused { revealCaret() }
    }
}
