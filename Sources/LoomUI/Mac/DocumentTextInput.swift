import AppKit
import LoomCore

public protocol LoomDocumentTextInput: LoomDocumentTextInputBase {
    var markedAttributes: [NSAttributedString.Key] { get }
    var undoManager: UndoManager? { get }
    func substring(in proposedRange: NSRange) -> (text: NSAttributedString, range: NSRange)?
    func accessibilityRange(at point: NSPoint) -> NSRange
    func allowsCommand(_ action: Selector) -> Bool?
    func validateItem(_ item: NSValidatedUserInterfaceItem) -> Bool?
    var draggedTypes: [NSPasteboard.PasteboardType] { get }
    func dragOperation(_ info: NSDraggingInfo, at point: NSPoint) -> NSDragOperation?
    func performDrop(_ info: NSDraggingInfo, at point: NSPoint) -> Bool?
    func endDrag()
    func acceptsService(sendType: NSPasteboard.PasteboardType?, returnType: NSPasteboard.PasteboardType?) -> Bool
    func writeSelection(to pasteboard: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool
    func readSelection(from pasteboard: NSPasteboard) -> Bool
    func performCommand(_ action: Selector, sender: Any?) -> Bool
    func menu(for event: NSEvent) -> NSMenu?
    func acceptsFirstMouse(_ event: NSEvent?) -> Bool?
}

public extension LoomDocumentTextInput {
    var markedAttributes: [NSAttributedString.Key] { [] }
    func validateItem(_ item: NSValidatedUserInterfaceItem) -> Bool? { nil }
    var draggedTypes: [NSPasteboard.PasteboardType] { [] }
    func dragOperation(_ info: NSDraggingInfo, at point: NSPoint) -> NSDragOperation? { nil }
    func performDrop(_ info: NSDraggingInfo, at point: NSPoint) -> Bool? { nil }
    func endDrag() {}
    func acceptsService(sendType: NSPasteboard.PasteboardType?, returnType: NSPasteboard.PasteboardType?) -> Bool { false }
    func writeSelection(to pasteboard: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool { false }
    func readSelection(from pasteboard: NSPasteboard) -> Bool { false }
    func menu(for event: NSEvent) -> NSMenu? { nil }
    func acceptsFirstMouse(_ event: NSEvent?) -> Bool? { nil }
}

public class LoomPageHostView: NSView, NSServicesMenuRequestor, NSTextInputClient, NSUserInterfaceValidations {
    public weak var documentTextInput: LoomDocumentTextInput? {
        didSet {
            if let types = documentTextInput?.draggedTypes, !types.isEmpty { registerForDraggedTypes(types) }
        }
    }
    public var onKeyboardFocus: ((Bool) -> Void)?, firstMouse: ((NSEvent?) -> Bool)?, onHostAppearanceChange: (() -> Void)?
    public var onVisibleRectChange: ((CGRect) -> Void)? { didSet { observeVisibleRect() } }
    public var hostAccessibilityHitTest: ((CGPoint, () -> Any?) -> Any?)?
    private var visibleRects = LoomVisibleRectObservation()
    deinit { visibleRects.removeObservers() }
    func observeVisibleRect() {
        guard visibleRects.restart(attached: window != nil, hasCallback: onVisibleRectChange != nil) else { return }
        let report: () -> Void = { [weak self] in self?.reportVisibleRect() }
        for view in sequence(first: self as LoomPlatformView, next: \.superview) {
            visibleRects.observers.append(NotificationCenter.default.observe(LoomPlatformView.frameDidChangeNotification, of: view, report))
            if view !== self, let clip = view as? NSClipView {
                clip.postsBoundsChangedNotifications = true
                visibleRects.observers.append(NotificationCenter.default.observe(LoomPlatformView.boundsDidChangeNotification, of: clip, report))
            }
        }
        reportVisibleRect()
    }
    private func reportVisibleRect() {
        guard window != nil, onVisibleRectChange != nil, visibleRects.update(visibleRect) else { return }
        onVisibleRectChange?(visibleRect)
    }
    public override func viewDidMoveToSuperview() { super.viewDidMoveToSuperview(); if window != nil { observeVisibleRect() } }
    @available(macOS 10.14, *)
    public override func viewDidChangeEffectiveAppearance() { super.viewDidChangeEffectiveAppearance(); onHostAppearanceChange?() }
    public override func acceptsFirstMouse(for event: NSEvent?) -> Bool {
        firstMouse?(event) ?? documentTextInput?.acceptsFirstMouse(event) ?? true
    }
    public var companions: [ObjectIdentifier: AnyObject] = [:]
    public var hostAccessibilityActions: [Selector: () -> Bool] = [:]
    public override func accessibilityPerformPress() -> Bool { hostAccessibilityActions[#selector(accessibilityPerformPress)]?() ?? super.accessibilityPerformPress() }
    public override func accessibilityPerformShowMenu() -> Bool { hostAccessibilityActions[#selector(accessibilityPerformShowMenu)]?() ?? super.accessibilityPerformShowMenu() }
    public override func isAccessibilitySelectorAllowed(_ selector: Selector) -> Bool { hostAccessibilityActions[selector] != nil || super.isAccessibilitySelectorAllowed(selector) }
    @objc public dynamic var isEditable: Bool { (documentTextInput as? LoomTextEditor)?.isEditable == true }
    private(set) var contextPaintCount = 0
    private var contextualPaint: LoomContextPaint? { didSet { contextPaintCount += 1 } }
    public func setContextualPaint(_ paint: LoomContextPaint?) {
        contextualPaint = paint
        needsDisplay = true
    }

    public func setContextualPaint(_ paint: LoomContextPaint?, invalidating rect: CGRect) {
        contextualPaint = paint
        if !rect.isNull, !rect.isEmpty { setNeedsDisplay(rect) }
    }

    public override func draw(_ dirtyRect: NSRect) {
        guard let contextualPaint, let context = NSGraphicsContext.current?.cgContext else { return }
        contextualPaint.draw(in: context, dirtyRect: dirtyRect)
    }

    public override func becomeFirstResponder() -> Bool {
        let accepted = super.becomeFirstResponder()
        if accepted { onKeyboardFocus?(true) }
        return accepted
    }

    public override func resignFirstResponder() -> Bool {
        documentTextInput?.unmark()
        let resigned = super.resignFirstResponder()
        if resigned { onKeyboardFocus?(false) }
        return resigned
    }

    public override func keyDown(with event: NSEvent) {
        if let documentTextInput, !hasMarkedText(), documentTextInput.handleKey(event) { return }
        if documentTextInput == nil || inputContext?.handleEvent(event) != true { super.keyDown(with: event) }
    }

    public override func responds(to aSelector: Selector!) -> Bool {
        if let aSelector, Self.documentTextInputActions.contains(aSelector) { return documentTextInput != nil }
        if let aSelector, Self.documentTextInputOptionalActions.contains(aSelector) { return documentTextInput?.allowsCommand(aSelector) != nil }
        return super.responds(to: aSelector)
    }

    public override func validRequestor(forSendType sendType: NSPasteboard.PasteboardType?, returnType: NSPasteboard.PasteboardType?) -> Any? {
        if let documentTextInput, documentTextInput.acceptsService(sendType: sendType, returnType: returnType) { return self }
        return super.validRequestor(forSendType: sendType, returnType: returnType)
    }

    public dynamic func writeSelection(to pboard: NSPasteboard, types: [NSPasteboard.PasteboardType]) -> Bool {
        documentTextInput?.writeSelection(to: pboard, types: types) ?? false
    }

    public dynamic func readSelection(from pboard: NSPasteboard) -> Bool { documentTextInput?.readSelection(from: pboard) ?? false }

    public override var canBecomeKeyView: Bool { documentTextInput == nil ? super.canBecomeKeyView : acceptsFirstResponder }
    public override var undoManager: UndoManager? { documentTextInput?.undoManager ?? super.undoManager }

    public override func menu(for event: NSEvent) -> NSMenu? { documentTextInput?.menu(for: event) ?? super.menu(for: event) }

    public dynamic func insertText(_ string: Any, replacementRange: NSRange) {
        guard let text = Self.inputText(string) else { return }
        documentTextInput?.insert(text, replacing: replacementRange)
    }

    public dynamic func setMarkedText(_ string: Any, selectedRange: NSRange, replacementRange: NSRange) {
        guard let text = Self.inputText(string) else { return }
        documentTextInput?.mark(text, selecting: selectedRange, replacing: replacementRange)
    }

    private static func inputText(_ raw: Any) -> String? {
        (raw as? String) ?? (raw as? NSAttributedString)?.string
    }

    public dynamic func unmarkText() { documentTextInput?.unmark() }
    public func hasMarkedText() -> Bool { markedRange().location != NSNotFound }
    public dynamic func markedRange() -> NSRange { documentTextInput?.markedRange ?? NSRange(location: NSNotFound, length: 0) }
    public dynamic func selectedRange() -> NSRange { documentTextInput?.selection ?? NSRange(location: NSNotFound, length: 0) }
    public func validAttributesForMarkedText() -> [NSAttributedString.Key] { documentTextInput?.markedAttributes ?? [] }

    public dynamic func attributedSubstring(forProposedRange range: NSRange, actualRange: NSRangePointer?) -> NSAttributedString? {
        guard let result = documentTextInput?.substring(in: range) else { return nil }
        actualRange?.pointee = result.range
        return result.text
    }

    public dynamic func firstRect(forCharacterRange range: NSRange, actualRange: NSRangePointer?) -> NSRect {
        guard let result = documentTextInput?.rect(for: range) else { return .zero }
        actualRange?.pointee = result.range
        return editorScreenRect(result.rect)
    }

    public dynamic func characterIndex(for screenPoint: NSPoint) -> Int {
        guard let documentTextInput else { return NSNotFound }
        guard let window else { return documentTextInput.selection.location }
        return documentTextInput.index(at: convert(window.convertPoint(fromScreen: screenPoint), from: nil))
    }

    public override func doCommand(by selector: Selector) {
        if !runCommand(selector, sender: nil) { super.doCommand(by: selector) }
    }

    public override func tryToPerform(_ action: Selector, with object: Any?) -> Bool {
        runCommand(action, sender: object) || super.tryToPerform(action, with: object)
    }

    @discardableResult @objc dynamic func runCommand(_ action: Selector, sender: Any?) -> Bool { documentTextInput?.performCommand(action, sender: sender) == true }

    public dynamic func validateUserInterfaceItem(_ item: NSValidatedUserInterfaceItem) -> Bool {
        guard let action = item.action else { return false }
        guard let documentTextInput else { return true }
        return LoomDocumentTextInputPolicy.validationResult(documentTextInput.validateItem(item), allows: documentTextInput.allowsCommand(action))
    }

    @objc public func cut(_ sender: Any?) { runCommand(#selector(cut(_:)), sender: sender) }
    @objc public func paste(_ sender: Any?) { runCommand(NSSelectorFromString("paste:"), sender: sender) }
    @objc public func undo(_ sender: Any?) { runCommand(#selector(undo(_:)), sender: sender) }
    @objc public func redo(_ sender: Any?) { runCommand(#selector(redo(_:)), sender: sender) }

    static let documentTextInputActions = Set(LoomDocumentTextInputPolicy.requiredActionNames.map(NSSelectorFromString))

    static let documentTextInputOptionalActions = Set(LoomDocumentTextInputPolicy.optionalActionNames.map(NSSelectorFromString))

    @objc(delete:) public func deleteSelection(_ sender: Any?) { runCommand(NSSelectorFromString("delete:"), sender: sender) }
    @objc public func pasteAsPlainText(_ sender: Any?) { runCommand(#selector(pasteAsPlainText(_:)), sender: sender) }
    @objc public func toggleContinuousSpellChecking(_ sender: Any?) { runCommand(#selector(toggleContinuousSpellChecking(_:)), sender: sender) }
    @objc public func toggleGrammarChecking(_ sender: Any?) { runCommand(#selector(toggleGrammarChecking(_:)), sender: sender) }
    @objc public func toggleAutomaticSpellingCorrection(_ sender: Any?) { runCommand(#selector(toggleAutomaticSpellingCorrection(_:)), sender: sender) }
    @objc public func toggleAutomaticQuoteSubstitution(_ sender: Any?) { runCommand(#selector(toggleAutomaticQuoteSubstitution(_:)), sender: sender) }
    @objc public func toggleAutomaticDashSubstitution(_ sender: Any?) { runCommand(#selector(toggleAutomaticDashSubstitution(_:)), sender: sender) }
    @objc public func toggleAutomaticTextReplacement(_ sender: Any?) { runCommand(#selector(toggleAutomaticTextReplacement(_:)), sender: sender) }
    @objc public func checkSpelling(_ sender: Any?) { runCommand(#selector(checkSpelling(_:)), sender: sender) }
    @objc public func showGuessPanel(_ sender: Any?) { runCommand(#selector(showGuessPanel(_:)), sender: sender) }
    @objc public func ignoreSpelling(_ sender: Any?) { runCommand(#selector(ignoreSpelling(_:)), sender: sender) }
    @objc public func changeSpelling(_ sender: Any?) { runCommand(#selector(changeSpelling(_:)), sender: sender) }
    @objc public func toggleSmartInsertDelete(_ sender: Any?) { runCommand(#selector(toggleSmartInsertDelete(_:)), sender: sender) }
    @objc public func toggleAutomaticLinkDetection(_ sender: Any?) { runCommand(#selector(toggleAutomaticLinkDetection(_:)), sender: sender) }
    @objc public func toggleAutomaticDataDetection(_ sender: Any?) { runCommand(#selector(toggleAutomaticDataDetection(_:)), sender: sender) }
    @objc public func replaceQuotesInSelection(_ sender: Any?) { runCommand(#selector(replaceQuotesInSelection(_:)), sender: sender) }
    @objc public func replaceDashesInSelection(_ sender: Any?) { runCommand(#selector(replaceDashesInSelection(_:)), sender: sender) }
    @objc public func replaceTextInSelection(_ sender: Any?) { runCommand(#selector(replaceTextInSelection(_:)), sender: sender) }
    @objc public func orderFrontSubstitutionsPanel(_ sender: Any?) { runCommand(#selector(orderFrontSubstitutionsPanel(_:)), sender: sender) }
    @objc public func startSpeaking(_ sender: Any?) { runCommand(#selector(startSpeaking(_:)), sender: sender) }
    @objc public func stopSpeaking(_ sender: Any?) { runCommand(#selector(stopSpeaking(_:)), sender: sender) }
    public override func uppercaseWord(_ sender: Any?) { sendEditingCommand(#selector(uppercaseWord(_:)), sender: sender) }
    public override func lowercaseWord(_ sender: Any?) { sendEditingCommand(#selector(lowercaseWord(_:)), sender: sender) }
    public override func capitalizeWord(_ sender: Any?) { sendEditingCommand(#selector(capitalizeWord(_:)), sender: sender) }
    @objc public func toggleBoldface(_ sender: Any?) { runCommand(#selector(toggleBoldface(_:)), sender: sender) }
    @objc public func toggleItalics(_ sender: Any?) { runCommand(#selector(toggleItalics(_:)), sender: sender) }
    @objc public func toggleUnderline(_ sender: Any?) { runCommand(#selector(toggleUnderline(_:)), sender: sender) }

    private func sendEditingCommand(_ action: Selector, sender: Any?) {
        if !runCommand(action, sender: sender) { _ = nextResponder?.tryToPerform(action, with: sender) }
    }

    public override func selectAll(_ sender: Any?) { sendEditingCommand(#selector(selectAll(_:)), sender: sender) }

    public override var accessibilityFocusedUIElement: Any? {
        documentTextInput != nil && window?.firstResponder === self ? self : super.accessibilityFocusedUIElement
    }
    public override func isAccessibilityElement() -> Bool { documentTextInput != nil || super.isAccessibilityElement() }
    public override func accessibilityRole() -> NSAccessibility.Role? { documentTextInput == nil ? super.accessibilityRole() : .textArea }
    public override func accessibilityParent() -> Any? {
        guard documentTextInput != nil else { return LoomPlatformView.accessibilityTreeEnabled() ? super.accessibilityParent() : nil }
        return window == nil ? nil : superview.flatMap { NSAccessibility.unignoredAncestor(of: $0) }
    }
    public override func accessibilityIsIgnored() -> Bool { documentTextInput == nil ? super.accessibilityIsIgnored() : false }
    public override func accessibilityLabel() -> String? { documentTextInput?.accessibility.label ?? super.accessibilityLabel() }

    public override func setAccessibilityLabel(_ label: String?) {
        guard let documentTextInput else { super.setAccessibilityLabel(label); return }
        documentTextInput.setAccessibilityLabel(label)
    }

    public override func accessibilityPlaceholderValue() -> String? { documentTextInput?.accessibility.placeholder ?? super.accessibilityPlaceholderValue() }
    public override func accessibilityValue() -> Any? { documentTextInput?.accessibility.value ?? super.accessibilityValue() }

    public override func isAccessibilityFocused() -> Bool { documentTextInput == nil ? super.isAccessibilityFocused() : window?.firstResponder === self }

    public override func setAccessibilityFocused(_ focused: Bool) {
        guard documentTextInput != nil else { super.setAccessibilityFocused(focused); return }
        if focused { window?.makeFirstResponder(self) }
    }

    public override func accessibilityNumberOfCharacters() -> Int { documentTextInput?.accessibility.characterCount ?? super.accessibilityNumberOfCharacters() }
    public override func accessibilitySelectedTextRange() -> NSRange { documentTextInput?.accessibility.selection ?? super.accessibilitySelectedTextRange() }

    public override func setAccessibilitySelectedTextRange(_ range: NSRange) {
        guard let documentTextInput else { super.setAccessibilitySelectedTextRange(range); return }
        documentTextInput.accessibilitySelect(range)
    }

    public override func accessibilitySelectedText() -> String? { documentTextInput?.accessibility.selectedText ?? super.accessibilitySelectedText() }

    public override func accessibilityVisibleCharacterRange() -> NSRange {
        documentTextInput?.accessibility.visibleCharacterRange ?? super.accessibilityVisibleCharacterRange()
    }

    public override func accessibilityInsertionPointLineNumber() -> Int {
        guard let documentTextInput else { return super.accessibilityInsertionPointLineNumber() }
        return accessibilityLine(for: documentTextInput.accessibility.selection.location)
    }

    public override func accessibilityLine(for index: Int) -> Int { documentTextInput?.accessibility.line(for: index) ?? super.accessibilityLine(for: index) }

    public override func accessibilityRange(forLine line: Int) -> NSRange {
        documentTextInput?.accessibility.range(forLine: line) ?? super.accessibilityRange(forLine: line)
    }

    public override func accessibilityString(for range: NSRange) -> String? {
        documentTextInput.map { $0.accessibility.string(for: range) } ?? super.accessibilityString(for: range)
    }

    public override func accessibilityAttributedString(for range: NSRange) -> NSAttributedString? {
        guard documentTextInput != nil else { return super.accessibilityAttributedString(for: range) }
        return accessibilityString(for: range).map { NSAttributedString(string: $0) }
    }

    public override func accessibilityRange(for index: Int) -> NSRange {
        documentTextInput?.accessibility.characterRange(at: index) ?? super.accessibilityRange(for: index)
    }

    public override func accessibilityRange(for point: NSPoint) -> NSRange {
        guard let documentTextInput else { return super.accessibilityRange(for: point) }
        guard let window else { return NSRange(location: NSNotFound, length: 0) }
        return documentTextInput.accessibilityRange(at: convert(window.convertPoint(fromScreen: point), from: nil))
    }

    public override func accessibilityFrame(for range: NSRange) -> NSRect {
        guard let documentTextInput else { return super.accessibilityFrame(for: range) }
        guard window != nil else { return .zero }
        return editorScreenRect(documentTextInput.accessibilityRect(for: range))
    }

    private func editorScreenRect(_ rect: NSRect) -> NSRect {
        guard let window else { return rect }
        return window.convertToScreen(convert(rect, to: nil))
    }
}

public extension LoomPageView {
    func routeCapturedPointer(_ event: NSEvent) -> Bool { routeCapturedPointer(event as LoomInputEvent) }
    func capturesGesture(_ event: NSEvent) -> Bool { capturesGesture(event as LoomInputEvent) }
    func deliverCapturedGesture(_ event: NSEvent) { deliverCapturedGesture(event as LoomInputEvent) }
    func routeGameKey(_ event: NSEvent, down: Bool) { routeGameKey(event as LoomInputEvent, down: down) }
}

extension LoomMultilineField {
    static func lineHeight(_ font: LoomFont) -> CGFloat { NSLayoutManager().defaultLineHeight(for: font) }

    static func lines(_ text: String, font: LoomFont, width: CGFloat, limit: Int) -> Int {
        guard !text.isEmpty else { return 1 }
        let storage = NSTextStorage(string: text, attributes: [.font: font])
        let manager = NSLayoutManager(), container = NSTextContainer(size: CGSize(width: max(1, width), height: .greatestFiniteMagnitude))
        container.lineFragmentPadding = 0
        manager.addTextContainer(container)
        storage.addLayoutManager(manager)
        manager.ensureLayout(for: container)
        var used = manager.usedRect(for: container).height
        if manager.extraLineFragmentTextContainer != nil { used = max(used, manager.extraLineFragmentRect.maxY) }
        return LoomFieldLines.count(filling: used, lineHeight: lineHeight(font), limit: limit)
    }
}

public typealias LoomSplitCursor = NSCursor

extension LoomSplit.Host {
    private struct WeakLiveResizeView {
        weak var view: LoomMacPageView?
    }

    func beginHandleLiveResize(in view: LoomPlatformView) {
        guard endResize == nil, view.window?.inLiveResize != true else { return }
        var views: [WeakLiveResizeView] = []
        func collect(_ parent: NSView) {
            for subview in parent.subviews {
                if let loom = subview as? LoomMacPageView { views.append(WeakLiveResizeView(view: loom)) }
                collect(subview)
            }
        }
        collect(view)
        endResize = {
            for entry in views { entry.view?.viewDidEndLiveResize() }
        }
        for entry in views { entry.view?.viewWillStartLiveResize() }
    }

    static let leftCursor = NSCursor.resizeLeft, rightCursor = NSCursor.resizeRight, bothCursor = NSCursor.resizeLeftRight, laysOutAfterFrame = false
    static var reducesMotion: Bool { LoomAccessibilityDisplay.reduceMotion() }

    static func isShowing(_ window: NSWindow) -> Bool { window.occlusionState.contains(.visible) }
}

extension LoomSplit {
    public typealias LayoutDirection = NSUserInterfaceLayoutDirection

    func configurePlatformHost() {
        view.userInterfaceLayoutDirection = .leftToRight
        view.pointerCursor = { [weak self] point in self?.hoverCursor(at: point) }
        view.firstMouse = { [weak self] event in self?.acceptsFirstMouse(for: event) ?? false }
        (view as? LoomMacPageView)?.hostAccessibilityChildren = { [weak self] fallback in self?.accessibilityChildren() ?? fallback() }
        host.trailingContainer.clipsContent(true)
    }

    private func accessibilityChildren() -> [Any]? {
        let panes = entries.compactMap { entry -> NSView? in
            guard let pane = entry.pane, pane.splitPaneIsLoaded else { return nil }
            let paneView = pane.splitPaneView
            return paneView.superview === view ? paneView : nil
        }
        let rest = view.subviews.filter { subview in !panes.contains { $0 === subview } }
        return NSAccessibility.unignoredChildren(from: panes + rest)
    }

    private func acceptsFirstMouse(for event: NSEvent?) -> Bool {
        guard let event else { return false }
        let point = view.convert(event.locationInWindow, from: nil)
        return inHandle(point) || backdropFrame?.contains(point) == true
    }

    func showResizeCursor() { resizeCursor.set() }
}

extension LoomSections.Host {
    func stop(_ index: Int) {
        contents[index]?.layer?.removeAnimation(forKey: "position")
    }

    func settlingX(_ index: Int) -> CGFloat? {
        guard let layer = contents[index]?.layer, layer.animation(forKey: "position") != nil else { return nil }
        return layer.presentation()?.frame.minX
    }

    func move(_ index: Int, to origin: CGPoint, completion: ((Bool) -> Void)? = nil) {
        guard let content = contents[index] else { return }
        var from = content.frame.origin
        if let layer = content.layer, layer.animation(forKey: "position") != nil, let p = layer.presentation() { from = p.frame.origin }
        content.layer?.removeAnimation(forKey: "position")
        content.setFrameOrigin(origin)
        guard from != origin, let layer = content.layer else { completion?(true); return }
        let slide = CASpringAnimation.slide("position", from: NSValue(point: from), to: NSValue(point: origin), playedIn: LoomSections.settleDuration)
        slide.fillMode = .forwards
        slide.delegate = completion.map(LoomAnimationCompletion.init)
        layer.add(slide, forKey: "position")
    }

    func preservePositionAnimation(from previous: NSView?, to content: NSView, placement: SectionPages.Placement) {
        if let running = previous?.layer?.animation(forKey: "position"),
           LoomSectionsPlan.shouldPreserveRunningAnimation(isDetached: placement == .detached, hasRunningAnimation: true),
           let layer = content.layer {
            layer.add(running, forKey: "position")
        }
    }
}

extension LoomSections {
    public var userInterfaceLayoutDirection: NSUserInterfaceLayoutDirection {
        get { rightToLeft ? .rightToLeft : .leftToRight }
        set {
            host.explicitRightToLeft = newValue == .rightToLeft
            view.needsLayout = true
        }
    }

    func configurePlatformHost() {
        view.hostHitTest = { [weak self] point, fallback in self?.hitTest(point, fallback) ?? fallback() }
        (view as? LoomMacPageView)?.hostAccessibilityChildren = { [weak self] fallback in self?.accessibilityChildren() ?? fallback() }
        guard hostsContent else { return }
        (view as? LoomMacPageView)?.hostAccessibilityHitTest = { [weak self] point, fallback in
            guard let self, LoomSectionsPlan.shouldHandleAccessibilityHit(hasWindow: self.isInWindow, pageOrderCount: self.pages.order.count) else { return fallback() }
            guard let selected = self.host.contents[self.selectedIndex], selected.superview === self.view,
                  selected.accessibilityFrame().contains(point) else {
                return self.view
            }
            return selected.accessibilityHitTest(point) ?? selected
        }
    }

    private func hitTest(_ point: NSPoint, _ fallback: () -> NSView?) -> NSView? {
        guard hostsContent, let hit = fallback() else { return fallback() }
        guard let index = page(containing: hit), index != selectedIndex else { return hit }
        let local = view.superview.map { view.convert(point, from: $0) } ?? point
        if let selected = host.contents[selectedIndex], selected.superview === view, let inner = selected.hitTest(local) { return inner }
        return view
    }

    private func page(containing hit: NSView) -> Int? {
        var current: NSView? = hit
        while let candidate = current, candidate !== view {
            if candidate.superview === view { return pages.order.first { host.contents[$0] === candidate } }
            current = candidate.superview
        }
        return nil
    }

    private func accessibilityChildren() -> [Any] {
        let shown = pages.order.compactMap { index -> NSView? in
            guard let content = host.contents[index], content.superview === view, !hostsContent || index == selectedIndex else { return nil }
            return content
        }
        return NSAccessibility.unignoredChildren(from: view.subviews.filter { subview in shown.contains { $0 === subview } })
    }
}
