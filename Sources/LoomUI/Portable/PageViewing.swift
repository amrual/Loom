import Foundation
import LoomApp
import LoomBridge
import LoomCore

package final class LoomPageViewState {
    var base: LoomTheme, tokens: LoomDocumentTokenState
    var owesAppearance = false, shaderGeneration = 0
    let themeListeners = LoomThemeListeners()
    var playing: Set<ObjectIdentifier> = []
    var makeHostField: LoomNativeControlFactory?
    var awaited: (id: String, flash: Bool)?
    var scrollInsets: (top: CGFloat, bottom: CGFloat)?
    var onPageScroll: ((any LoomScrollMetrics) -> Void)?, shownScroll: CGPoint?
    var landing: (goal: CGFloat?, reply: (Bool) -> Void)?
    let scrollFollowers = LoomThemeListeners()
    init(theme: LoomTheme, tokens: LoomDocumentTokenState) { (base, self.tokens) = (theme, tokens) }
}

package protocol LoomPageViewing: LoomPageHolder, LoomRuntimeDelegate {
    var state: LoomPageViewState { get }
    var secretInputs: [String: (field: LoomSecretField, input: LoomFieldSecretInput)] { get set }
    var isRightToLeftLayout: Bool { get }
    func present(appearance changed: Bool)
    func updateNow()
    func flashReveal(_ frame: CGRect)
    func themeChanged()
    func undress(_ view: LoomPlatformView)
    func focus(_ field: (any LoomNativeTextInput)?) -> Bool
    func announceFocus()
    var scrollElasticity: LoomScrollElasticity { get }
}

package extension LoomPageViewing {
    func loomRuntime(_ runtime: LoomRustSession, emitted name: String, args: [LoomApp.Value]) { page?.emit(name, args) }
    func loomRuntimeNeedsFlush(_ runtime: LoomRustSession) {
        needsLayout = true
        if window == nil { DispatchQueue.main.async { [weak self] in self?.updateNow() } }
    }

    var theme: LoomTheme { state.base }
    func replaceTheme(_ next: LoomTheme) {
        dress(next)
        state.owesAppearance = true
        resourcesChanged()
    }
    var loomBackingScale: LoomApp.Value { .double(text.scale) }
    func loomObserveTheme(_ changed: @escaping () -> Void) -> () -> Void { state.themeListeners.add(changed) }
    func dress(_ theme: LoomTheme) {
        let changes = state.base.identity != theme.identity || state.base.isDark != theme.isDark
        defer { if changes { state.themeListeners.notify() } }
        state.base = theme
        state.tokens.read(from: session)
        text.theme = theme.applyingDocumentTokens(session.document.meta, state: state.tokens.value)
        themeChanged()
    }

    var pagerBlocksSwipeBack: Bool {
        updateNow()
        return session.handle?.observe([.string("pagerBlocksSwipeBack")])?.firstFlag == true
    }
    func resourcesChanged() {
        guard page?.closed == false, session.request([.string("mediaChanged"), .null]) != nil else { return }
        session.dirty = true
        needsLayout = true
    }
    func setSecretText(_ text: String?, for name: String) {
        guard !name.isEmpty, self.text.setSecretText(text, for: name) else { return }
        state.shaderGeneration &+= 1
        resourcesChanged()
    }
    func invalidateMedia(_ matching: (String) -> Bool) {
        let names = slots.mounts.values.compactMap { matching($0.element.style.image) ? LoomApp.Value.string($0.element.style.image) : nil }
        guard !names.isEmpty, session.request([.string("mediaChanged"), .list(names)]) != nil else { return }
        session.dirty = true
        present(appearance: false)
    }

    func interactiveRegion(at point: CGPoint) -> (id: String, frame: CGRect)? {
        guard self.page?.closed == false, let page = session.handle, var hit = page.observe([.string("tap"), .double(point.x), .double(point.y)]),
              let key = hit.integer(8), hit.integer(4) != nil, hit.double() != nil, hit.double() != nil, let frame = hit.rect(),
              var name = page.observe([.string("elementName"), .int(Int(truncatingIfNeeded: key))]), let id = name.text(), !id.isEmpty else { return nil }
        return (id, frame)
    }

    func revealWhenReady(id: String, flash: Bool) {
        state.awaited = (id, flash)
        DispatchQueue.main.async { [weak self] in self?.revealAwaited() }
    }
    private func revealAwaited() {
        guard let next = state.awaited else { return }
        state.awaited = nil
        updateNow()
        if !reveal(id: next.id, animated: true, flash: next.flash), state.awaited == nil { state.awaited = next }
    }
    func measurePage(in size: CGSize) -> CGSize {
        let limits = [size.width, size.height].map { LoomApp.Value.double($0.isFinite ? $0 : -1) }
        var reply = session.handle?.observe([.string("measure")] + limits + [surface[7], .double(text.scale), .double(1), .bool(isRightToLeftLayout)])
        return reply?.size() ?? .zero
    }
    func revealMinimalWhenReady(id: String, edge: String, previous: String?) {
        guard let edge = LoomRevealEdge(rawValue: edge) else { return }
        DispatchQueue.main.async { [weak self] in
            guard let self, page?.closed == false else { return }
            updateNow()
            guard let handle = session.handle else { return }
            if handle.enqueueScroll(id, kind: edge == .top ? 5 : 6, anchor: previous ?? "", animated: !reducedMotion) { present(appearance: false) }
        }
    }

    func reveal(id: String, animated: Bool, flash: Bool) -> Bool {
        guard !id.isEmpty, page?.closed == false, let handle = session.handle,
              handle.enqueueScroll(id, kind: 4, value: text.scale, animated: animated && !reducedMotion) else { return false }
        present(appearance: false)
        guard session.handle === handle, let frame = handle.pageRect(id, true, false) else { return false }
        if flash { flashReveal(frame) }
        return true
    }

    func requestScroll(_ request: LoomScrollRequest) {
        guard page?.closed == false, let handle = session.handle else { return }
        let taken = request.enqueue { handle.enqueueScroll($0, kind: $1, anchor: $2, value: $3, animated: $4 && !reducedMotion, duration: $5) }
        if taken { loomRuntimeNeedsFlush(session) }
    }

    func setScrollInsets(top: CGFloat, bottom: CGFloat) {
        guard state.scrollInsets.map({ $0 == (top, bottom) }) != true else { return }
        state.scrollInsets = (top, bottom)
        needsLayout = true
    }
    func sendElasticity() { _ = session.pointer([.int(23), .bool(scrollElasticity != .none)], window: .zero, flags: 0, time: Date().timeIntervalSince1970) }
    func followPageScroll(_ report: @escaping (any LoomScrollMetrics) -> Void) { (state.onPageScroll, state.shownScroll) = (report, LoomPageScroll(session.handle)?.scrollOffset) }
    func awaitScroll(_ reply: ((Bool) -> Void)?) {
        let replaced = state.landing
        state.landing = reply.map { (nil, $0) }
        replaced?.reply(false)
    }
    func reportScroll() {
        state.scrollFollowers.notify()
        guard state.onPageScroll != nil || state.landing != nil, page?.closed == false, let scroll = LoomPageScroll(session.handle) else { return }
        defer { land(scroll) }
        guard let onPageScroll = state.onPageScroll, scroll.scrollOffset != state.shownScroll else { return }
        let moved = state.shownScroll != nil
        state.shownScroll = scroll.scrollOffset
        if moved { onPageScroll(scroll) }
    }

    private func land(_ scroll: LoomPageScroll) {
        guard let landing = state.landing else { return }
        if let goal = scroll.goal { state.landing?.goal = goal; return }
        state.landing = nil
        landing.reply(landing.goal.map { abs($0 - scroll.scrollOffset.y) < 0.5 } ?? true)
    }

    func releaseReusableMedia() {
        for control in reusableMedia.values.joined() {
            (control as? LoomNativePlaybackControl)?.setPlayable(false)
            undress(control.view)
            control.mountHost.removeFromSuperview()
        }
        reusableMedia = [:]
    }
    func releaseSlot(_ element: Element) {
        if let hosted = element.renderObject as? LoomHostedLayer {
            element.renderObject = nil
            hosted.setPlayable(false)
            hosted.mount(in: nil)
            hosted.layer.removeFromSuperlayer()
            return
        }
        guard let control = element.renderObject as? LoomNativeControl else { return }
        element.renderObject = nil
        state.playing.remove(ObjectIdentifier(control))
        (control as? LoomNativePlaybackControl)?.setPlayable(false)
        undress(control.view)
        control.mountHost.removeFromSuperview()
    }
    var mediaMeasure: LoomNativeControlMeasure? {
        get { text.measureMedia }
        set { text.measureMedia = newValue; resourcesChanged() }
    }
    func native(id: String) -> (element: Element, control: LoomNativeControl)? {
        guard !id.isEmpty, let element = slots.mounts.values.first(where: { $0.element.style.id == id })?.element else { return nil }
        return (element.renderObject as? LoomNativeControl).map { (element, $0) }
    }
    func nativeView(id: String) -> LoomPlatformView? { native(id: id)?.control.view }

    @discardableResult func pointer(_ kind: Int, _ event: LoomPlatformEvent, _ extra: [LoomApp.Value], at place: CGPoint? = nil) -> Bool {
        pointer(kind, at: convert(place ?? event.locationInWindow, from: nil), window: event.locationInWindow, flags: event.eventModifiers.rawValue, extra)
    }
    func fieldTaking(_ event: LoomPlatformEvent) -> UInt64? {
        let point = convert(event.locationInWindow, from: nil)
        var reply = session.handle?.observe([.string("fieldTakesPress"), .double(point.x), .double(point.y)])
        return reply?.integer(8)
    }
    func press(_ event: LoomPlatformEvent) -> Bool {
        guard event.eventModifiers.contains(.control), fieldTaking(event) == nil else { pointer(0, event, [.int(event.clickCount)]); return false }
        pointer(7, event, [])
        (windowPress, pressesEntry) = (nil, false)
        return event.clickCount == 1
    }
    func release(_ event: LoomPlatformEvent) {
        if windowPress != nil, event.eventModifiers.contains(.control) || !pressReachesWindow(event.locationInWindow) { pointer(7, event, []) }
        else { pointer(1, event, [.null, .bool(false)]) }
        windowPress = nil
    }
    func drag(_ event: LoomPlatformEvent) -> Bool {
        pointer(6, event, [.double(dragThreshold)])
        guard pressesEntry else { return true }
        let point = convert(event.locationInWindow, from: nil)
        send([.int(21), .double(point.x), .double(point.y), .bool(event.eventModifiers.contains(.shift))])
        return false
    }
    func rightDrag(_ kind: Int, _ event: LoomPlatformEvent) -> Bool { pointer(kind, event, [.double(dragThreshold), .int(Int(event.eventModifiers.rawValue))]) }
    func leave(_ event: LoomPlatformEvent) {
        guard page?.closed == false else { return }
        for left: [LoomApp.Value] in [[.int(2)], [.int(2), .null]] where session.pointer(left, window: event.locationInWindow, flags: event.eventModifiers.rawValue, time: Date().timeIntervalSince1970)?.changed == true { needsLayout = true }
    }
    func wheel(_ event: LoomPlatformEvent) -> Bool {
        let raw = event.rawScrollDelta
        return pointer(3, event, [.double(event.scrollingDeltaX), .double(event.scrollingDeltaY),
                                  .int(Int(event.eventPhase.rawValue)), .int(Int(event.eventMomentum.rawValue)),
                                  .bool(event.hasPreciseScrollingDeltas), .int(Int(event.eventModifiers.rawValue)),
                                  .bool(event.isDirectionInvertedFromDevice), .double(raw.x), .double(raw.y),
                                  .int(raw.count), .double(event.timestamp)])
    }
    func pagerWheel(_ event: LoomInputEvent) -> Bool {
        guard session.document.uses(.pager), page?.closed == false else { return false }
        updateNow()
        let p = convert(event.locationInWindow, from: nil)
        let answer = session.pointer([.int(29), .double(p.x), .double(p.y), .double(event.scrollingDeltaX), .double(event.scrollingDeltaY),
                                      .int(Int(event.eventPhase.rawValue)), .int(Int(event.eventMomentum.rawValue)), .bool(LoomPlatformView.isScrollInverted)],
                                     window: event.locationInWindow, flags: UInt(event.eventModifiers.rawValue), time: Date().timeIntervalSince1970)
        if answer?.changed == true { needsLayout = true }
        return answer.map { $0.flags & 4 != 0 } == true
    }

    func hostField(_ identity: UInt64) -> LoomNativeTextInput? { slots.mounts[identity]?.element.renderObject as? LoomNativeTextInput }
    func hostField(id: String) -> (element: Element, input: LoomNativeTextInput)? {
        guard state.makeHostField != nil, !id.isEmpty else { return nil }
        updateNow()
        guard var reply = session.handle?.observe([.string("firstEditor"), .string(id)]), let key = reply.integer(8),
              let element = slots.mounts[key]?.element, let input = element.renderObject as? LoomNativeTextInput else { return nil }
        return (element, input)
    }
    @discardableResult func traverse(forward: Bool) -> Bool {
        let moved = send([.int(5), .bool(forward)])
        if state.makeHostField != nil {
            updateNow()
            if let field = editing?.field, let input = hostField(field) { _ = focus(input) }
        }
        if moved { announceFocus() }
        return moved
    }

    func secretField(_ name: String) -> LoomSecretField {
        if let bound = secretInputs[name] { return bound.field }
        let field = LoomSecretField()
        bindSecretField(name, field)
        return field
    }

    func bindSecretField(_ name: String, _ field: LoomSecretField) {
        guard !name.isEmpty, secretInputs[name]?.field !== field else { return }
        secretInputs[name]?.field.follow(nil)
        secretInputs[name] = (field, LoomFieldSecretInput(read: { [weak self] in self?.typedSecret(name) ?? "" }, write: { [weak self] text in
            guard let self, session.handle?.observe([.string("secretField"), .string(name), .string(text)])?.firstFlag == true else { return }
            needsLayout = true
        }, submit: { [weak self] _ in
            guard let self, focusSecret(name) else { return }
            send([.int(11), .int(36), .null, .int(0)], editor: editing?.id)
        }))
        followSecretFields()
    }

    private func focusSecret(_ name: String) -> Bool {
        guard var found = session.handle?.observe([.string("fieldOrder"), .string(name), .bool(true)]), let id = found.integer(8),
              send([.int(16), .int(Int(truncatingIfNeeded: id)), .int(0)]) else { return false }
        return focus(nil)
    }

    private func typedSecret(_ name: String) -> String? {
        var reply = session.handle?.observe([.string("secretField"), .string(name)])
        return reply?.text()
    }

    func followSecretFields() {
        for (name, bound) in secretInputs {
            let hosted = slots.mounts.values.lazy.filter { $0.element.style.secretField == name }.compactMap { $0.element.renderObject as? LoomSecretInput }.first
            bound.field.follow(hosted ?? (typedSecret(name) == nil ? nil : bound.input)) { [weak self, weak hosted] in
                guard let self, window != nil else { return false }
                return hosted.map { self.focus($0) } ?? focusSecret(name)
            }
        }
    }

    var selectedPageText: (id: String, range: NSRange, text: String)? {
        guard var reply = session.handle?.observe([.string("selectionCopy"), .bool(true)]),
              let id = reply.text(), let start = reply.count(), let text = reply.text() else { return nil }
        return (id, NSRange(location: start, length: text.utf16.count), text)
    }
    func clearTextSelection(inID id: String) {
        if session.handle?.observe([.string("selectionCopy"), .string(id), .bool(true)])?.firstFlag == true { needsLayout = true }
    }
    var firstEditor: UInt64? {
        guard page?.closed == false, NodeKind.pageEditors.contains(where: session.document.has),
              var reply = session.handle?.observe([.string("firstEditor")]) else { return nil }
        return reply.integer(8)
    }
    var hasTextInput: Bool { firstEditor != nil }
    var hasEnteredText: Bool {
        if slots.mounts.values.contains(where: { $0.element.kind == .textField && !$0.element.style.text.isEmpty }) { return true }
        guard var reply = editing?.body, let text = reply.text(), reply.count() != nil, let anchor = reply.count(), let caret = reply.count() else { return false }
        return !text.isEmpty || max(anchor, caret) > 0
    }
    var typedField: (id: String, isSecret: Bool)? {
        guard let id = editing?.id, var reply = session.handle?.observe([.string("editing"), id, .string("paste")]),
              let name = reply.text(), let secret = reply.byte() else { return nil }
        return (name, secret == 1)
    }
    var ranges: (selected: NSRange, marked: NSRange)? {
        guard var reply = editing?.body, reply.text() != nil, reply.count() != nil,
              let anchor = reply.count(), let caret = reply.count(), let from = reply.count(), let to = reply.count(), to >= from else { return nil }
        return (NSRange(location: min(anchor, caret), length: abs(caret - anchor)),
                NSRange(location: from == UInt32.max ? NSNotFound : from, length: to - from))
    }
}

extension NodeKind {
    static let pageEditors: Set<NodeKind> = [.textField, .searchField, .tokenField, .codeField, .timePicker, .keyEntry]
}
