import Foundation
import LoomBridge
import LoomCore
import LoomCoreAnimationCA

extension TextBox {
    func selectedSpans(_ range: NSRange) -> LoomRichText? {
        hostSpans.map { $0.rich.slice(range) } ?? key.selectedSpans(range, of: string)
    }
    func covers(_ p: CGPoint) -> Bool { p.x >= 0 && p.y >= 0 && p.x <= size.width && p.y <= size.height }
    var copied: LoomCopiedText { LoomCopiedText(string: string, isHosted: key.host != nil, attributed: attributed, spans: selectedSpans) }
}

final class LoomTextSelection {
    weak var element: Element?, anchorElement: Element?
    var range = LoomTextSelectionRules.none, string: NSString = ""
    var anchor: CGPoint?, downLocation: CGPoint?
    weak var observedWindow: LoomHostWindow?

    var hasSelection: Bool { element != nil && range.location != NSNotFound }
}

extension LoomView {
    func textBox(_ e: Element) -> TextBox? {
        guard e.kind == .text, !e.style.hidden else { return nil }
        guard rustDeferredLayout, rustPage?.isLive == true else { return e.textLayout as? TextBox }
        if rustPage?.ownsText(e) == true { return textSystem.box(e, maxWidth: e.frame.width) }
        if e.frame.width <= 0 { _ = placesFromPage() }
        guard e.frame.width > 0 else { return nil }
        guard let handle = runtime.pageSession?.handle else { return textSystem.box(e, maxWidth: max(0, e.frame.width - e.style.padding.horizontal)) }
        var style = Style()
        guard var reader = handle.observe([.string("textLeaf"), .int(Int(e.node)), .string(e.style.id), .int(e.locals.last?.asInt ?? -1)]),
              let width = reader.double(), let leaf = reader.readLeaf(into: &style) else { return nil }
        return textSystem.box(style, font: leaf.font, foreground: leaf.foreground, maxWidth: width)
    }

    func textPoint(_ e: Element, _ box: TextBox, root p: CGPoint) -> CGPoint {
        let local = drawnPoint(p, in: e) ?? CGPoint(x: -CGFloat.greatestFiniteMagnitude, y: -CGFloat.greatestFiniteMagnitude)
        return textPoint(e, box, local: local)
    }

    func textPoint(_ e: Element, _ box: TextBox, local: CGPoint) -> CGPoint {
        let origin = TextLayer.origin(box, bounds: CGRect(origin: .zero, size: e.frame.size), inset: e.style.padding, align: e.style.textAlign)
        return CGPoint(x: local.x - origin.x, y: local.y - origin.y)
    }

    func hitTextBox(at p: CGPoint, query: String = "textTarget", matching accepts: (Element) -> Bool) -> (Element, TextBox, CGPoint)? {
        if let hit = rustPage?.text(at: projectedPoint(fromView: p), query: query), accepts(hit.element), let box = textBox(hit.element) {
            return (hit.element, box, textPoint(hit.element, box, local: hit.local))
        }
        if rustDeferredLayout { return nil }
        guard let (e, _) = hitTextInteraction(at: p, matching: { $0.kind == .text && accepts($0) }), let box = textBox(e) else { return nil }
        return (e, box, textPoint(e, box, root: p))
    }

    func selectableText(at p: CGPoint) -> (Element, TextBox, CGPoint)? {
        guard let hit = hitTextBox(at: p, query: "selectableTarget", matching: { $0.style.selectable }), hit.1.covers(hit.2) else { return nil }
        return hit
    }

    var activeTextSelection: (element: Element, range: NSRange)? {
        if rustDeferredLayout, textSelection.hasSelection { dropStaleTextSelection() }
        return textSelection.hasSelection ? textSelection.element.map { ($0, textSelection.range) } : nil
    }

    var selectionContext: (enabled: Bool, reset: Bool) {
        let enabled = permitsTextSelection?() != false
        return (enabled, !enabled && (textSelection.element != nil || textSelection.anchorElement != nil))
    }
    func selectionColor(for element: Element) -> CGColor {
        if window?.isKeyWindow == false { return LoomSelectionColors.inactive }
        return textSelectionColor?(element) ?? theme.colorOrNil(.token("selection")) ?? theme.color(.token("accent"), default: "accent").copy(alpha: 0.3) ?? LoomSelectionColors.system
    }

    public func setTextSelection(_ e: Element?, _ range: NSRange) {
        let e = rustDeferredLayout ? e.map { rustPage?.selectionTarget($0) ?? $0 } : e
        guard e == nil || textSelectionPermitted else { return }
        if let e, range.location != NSNotFound {
            guard let text = textBox(e)?.string, LoomTextSelectionRules.holds(range, length: text.length) else { return }
            (textSelection.element, textSelection.range, textSelection.string) = (e, range, text)
        } else { (textSelection.element, textSelection.range, textSelection.string) = (nil, LoomTextSelectionRules.none, "") }
        rustPage?.showSelection()
    }

    func dropStaleTextSelection() {
        guard let box = textSelection.element.flatMap({ textBox($0) }), !box.string.isEqual(textSelection.string) else { return }
        setTextSelection(nil, LoomTextSelectionRules.none)
    }

    func preservesSelection(on target: Element) -> Bool {
        guard let preserve = preservesTextSelectionOnPress, let element = textSelection.element, hasTextSelection(in: element) else { return false }
        return preserve(element, target)
    }

    public func clearTextSelection(in element: Element) {
        if textSelection.element === element || textSelection.anchorElement === element { clearTextSelection() }
    }

    public func clearTextSelection() {
        (textSelection.anchor, textSelection.anchorElement) = (nil, nil)
        if textSelection.hasSelection { setTextSelection(nil, LoomTextSelectionRules.none) }
    }

    func refreshSelectionColor() {
        guard textSelectionPermitted else { clearTextSelection(); return }
        if textSelection.element != nil { rustPage?.showSelection() }
    }

    func observeKeyWindow(_ window: LoomHostWindow?) {
        _ = LoomWindowActivity.shared.follow(window, insteadOf: textSelection.observedWindow, for: self)
        textSelection.observedWindow = window
        if window != nil { refreshWindowPlayback() }
    }

    func windowKeyChanged() { refreshSelectionColor(); refreshWindowPlayback() }

    private func refreshWindowPlayback() {
        refreshSpoilerPlayback()
        syncInactivePause()
        syncWindowMaterials()
    }

    func selectionMouseDown(_ event: LoomInputEvent, _ p: CGPoint) -> Bool {
        guard textSelectionPermitted else { clearTextSelection(); return false }
        let shift = event.eventModifiers.contains(.shift), native = usesNativeParagraphTextInteraction
        if !shift { clearTextSelection() }
        guard let (e, box, local) = selectableText(at: p), !native || !e.style.disabled else { return false }
        let line = box.findIndex(local)
        guard line != -1, !box.isOutsideText(local, line: line, nativeParagraph: native) else { return false }
        if !native || !shift { window?.makeFirstResponder(self) }
        if !shift { (textSelection.anchorElement, textSelection.anchor, textSelection.downLocation) = (e, local, event.locationInWindow) }
        return true
    }

    func selectionMouseDragged(_ event: LoomInputEvent) -> Bool {
        guard textSelectionPermitted else { clearTextSelection(); return false }
        guard let e = textSelection.anchorElement, let anchor = textSelection.anchor, let box = textBox(e) else { return false }
        let current = textPoint(e, box, root: convert(event.locationInWindow, from: nil)), twice = event.clickCount == 2
        guard let range = box.selectedRange(start: anchor, current: current, byWord: twice, whole: e.style.selectWhole,
                                            press: textSelection.downLocation.map { [$0, event.locationInWindow] } ?? [], page: runtime.pageSession?.handle) else { return true }
        textSelection.downLocation = nil
        setTextSelection(e, range)
        return true
    }

    func selectionMouseUp(_ event: LoomInputEvent) -> Bool {
        guard textSelectionPermitted else { clearTextSelection(); return false }
        let p = convert(event.locationInWindow, from: nil), native = usesNativeParagraphTextInteraction, clicks = event.clickCount
        let anchored = textSelection.anchorElement, pressed = textSelection.anchor, selected = textSelection.hasSelection
        (textSelection.anchor, textSelection.anchorElement, textSelection.downLocation) = (nil, nil, nil)
        if clicks >= 2, let e = anchored ?? (native ? selectableText(at: p)?.0 : nil), let box = textBox(e) {
            let local = textPoint(e, box, root: p)
            func word(_ point: CGPoint) -> NSRange? { box.wordRange(at: point, nativeParagraph: native) }
            if clicks == 2, let pressed, textSelection.element === anchored, textSelection.range.length > 0, word(pressed) != word(local) { return true }
            let unit = LoomTextPress.unit(clicks: clicks, selectsWhole: e.style.selectWhole)
            let range = unit == .paragraph ? box.paragraphRange(at: local, nativeParagraph: native) : unit == .whole ? NSRange(location: 0, length: box.string.length) : word(local)
            if let range { setTextSelection(e, range) }
            return true
        }
        if clicks == 1, event.eventModifiers.contains(.shift), selected, let e = textSelection.element, let box = textBox(e) {
            if anchored == nil, isTextInteractionOccluded(at: p, matching: { $0 === e }) { return false }
            let index = box.findCharacterIndex(textPoint(e, box, root: p), nativeParagraph: native, allowsEnd: true), range = textSelection.range
            setTextSelection(e, NSRange(LoomTextPress.extended(range.location..<NSMaxRange(range), to: index)))
            return true
        }
        return selected || anchored != nil
    }

    func refreshSpoilerPlayback() {
        renderer.dustFrozen = freezesWindowParticles
        refreshInlinePlayback()
    }

    var showsHostedLayers: Bool {
        guard playbackActive, let window, !isHiddenOrHasHiddenAncestor else { return false }
        return LoomFrameClock.assumeVisible || window.occlusionState.contains(.visible)
    }

    func refreshParticlePlayback() {
        guard let emitters = renderer.particleEmitters, emitters.count > 0, let root = layer else { return }
        let visible = playbackActive && !freezesWindowParticles && !isHiddenOrHasHiddenAncestor && window?.isVisible == true && !coveredByModal ? visibleRect : .null
        for emitter in emitters.allObjects {
            var area = visible, layer: CALayer? = emitter
            let reach = visible.intersection(emitter.convert(emitter.bounds.insetBy(dx: -emitter.spill, dy: -emitter.spill), to: root))
            while let current = layer, current !== root, !area.isEmpty, !current.isHidden, current.opacity > 0 {
                if current === emitter || current.masksToBounds { area = area.intersection(current.convert(current.bounds, to: root)) }
                if current.superlayer?.sublayers?.reversed().prefix(while: { $0 !== current }).contains(where: { cover in
                    cover.zPosition >= current.zPosition && !cover.isHidden && cover.opacity == 1 && cover.backgroundColor?.alpha == 1 &&
                    cover.mask == nil && cover.compositingFilter == nil && cover.animationKeys() == nil &&
                    cover.bounds.insetBy(dx: cover.cornerRadius, dy: cover.cornerRadius).contains(cover.convert(reach, from: root))
                }) == true { break }
                layer = current.superlayer
            }
            SpoilerDust.freeze(emitter, layer !== root || area.isEmpty)
        }
    }

    public func refreshInlinePlayback() {
        refreshParticlePlayback()
        inlinePlaybackRuns &+= 1
        renderer.updateHostedVisibility()
        guard renderer.hasPlayableMedia else { return }
        guard let window, !isHiddenOrHasHiddenAncestor, let layer else { return stopInlinePlayback() }
        let covered = coveredByModal, active = window.isForeground && !covered, canShow = showsHostedLayers && (active || renderer.playsInBackgroundWindow)
        guard canShow || (!covered && renderer.viewportPlaybackHosts.count > 0) else { return stopInlinePlayback() }
        renderer.backgroundPlayback = canShow && !active
        let visible = visibleRect, attachedViewport = visible.isEmpty ? nil : layer.convert(visible, to: content)
        let starts = hostedPace.starts(in: visible, at: renderer.hostedStartClock())
        (renderer.hostedStartDwell, renderer.hostedStartBudget) = (starts.dwell, starts.budget)
        renderer.hostedScrollVelocity = hostedPace.velocity
        renderer.heldHostedStarts = false
        if !renderer.nativePlayback.isEmpty { updateNativePlayback(visible: canShow ? visible : nil) }
        renderer.updateInlinePlayback(visible: canShow ? attachedViewport : nil, attachedViewport: !covered ? attachedViewport : nil)
        if renderer.heldHostedStarts, !hostedPace.retries {
            hostedPace.retries = true
            DispatchQueue.main.asyncAfter(deadline: .now() + LoomHostedPace.dwell + 0.02) { [weak self] in
                guard let self else { return }
                self.hostedPace.retries = false
                self.refreshInlinePlayback()
            }
        }
    }

    private func stopInlinePlayback() {
        renderer.backgroundPlayback = false
        if !renderer.nativePlayback.isEmpty { updateNativePlayback(visible: nil) }
        renderer.updateInlinePlayback(visible: nil)
    }

    func updateNativePlayback(visible: CGRect?) {
        let dwell = visible == nil ? 0 : renderer.hostedStartDwell
        let now = dwell > 0 ? renderer.hostedStartClock() : 0
        var budget = renderer.hostedStartBudget
        for (id, slot) in renderer.nativePlayback {
            guard let control = slot.control else { renderer.nativePlayback[id] = nil; continue }
            var playable = false, leaves = false
            if let visible, !renderer.backgroundPlayback || control.playsInBackgroundWindow {
                let view = control.view
                if view.window != nil, !view.isHidden, view.superview != nil {
                    let rect = view.convert(view.bounds, to: self)
                    playable = rect.intersects(LoomHostedPlayback.area(visible, playing: slot.playing && dwell == 0))
                    if playable, control.clipsToScrollViewport, let e = slot.element, let viewport = horizontalViewport(of: e) { playable = rect.intersects(viewport) }
                    if playable, dwell > 0, !slot.playing { leaves = renderer.leavesBeforeFirstFrame(rect, visible: visible) }
                }
            }
            slot.visibleSince = playable ? slot.visibleSince : 0
            guard slot.playing != playable else { continue }
            if playable, budget < .max {
                if slot.visibleSince == 0 { slot.visibleSince = now }
                if leaves || now - slot.visibleSince < dwell || budget <= 0 { renderer.heldHostedStarts = true; continue }
                budget -= 1
            }
            slot.playing = playable
            control.setPlayable(playable)
        }
        renderer.hostedStartBudget = budget
    }

    private func horizontalViewport(of e: Element) -> CGRect? {
        var viewport: CGRect?, ancestor = e.parent
        while let x = ancestor {
            ancestor = x.parent
            guard x.kind == .hscroll, !x.style.pager else { continue }
            guard let rect = rustPage?.isLive == true ? rustPage?.shownFrame(of: x).map(viewRect(fromProjection:)) : renderer.layerFrameInRoot(x) else { continue }
            viewport = viewport.map { $0.intersection(rect) } ?? rect
        }
        return viewport
    }

    func scheduleInlinePlayback() {
        inlinePlaybackScheduledRuns = inlinePlaybackRuns
        guard !inlinePlaybackScheduled else { return }
        inlinePlaybackScheduled = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.inlinePlaybackScheduled = false
            guard self.inlinePlaybackRuns == self.inlinePlaybackScheduledRuns else { return }
            self.refreshInlinePlayback()
        }
    }

    func spoiler(at p: CGPoint) -> TextLayer? { spoilerHit(at: p)?.layer }

    func spoilerHit(at p: CGPoint) -> (element: Element, layer: TextLayer)? {
        guard pointerCensus.contains(.markupText), let (e, local) = hitTextInteraction(at: p, matching: { $0.kind == .text && !$0.style.disabled && TextSystem.hasMarkup($0) }), let box = e.textLayout as? TextBox, !box.spoilers.isEmpty, let layer = e.renderObject as? TextLayer, !layer.revealed else { return nil }
        let o = TextLayer.origin(box, bounds: CGRect(origin: .zero, size: e.frame.size), inset: e.style.padding, align: e.style.textAlign)
        return box.spoiler(at: CGPoint(x: local.x - o.x, y: local.y - o.y)) ? (e, layer) : nil
    }

    func revealSpoiler(_ hit: (element: Element, layer: TextLayer)) {
        hit.layer.reveal()
        LoomTextActionHit(element: hit.element, index: 0, id: "spoiler", frame: CGRect(origin: .zero, size: hit.element.frame.size)).perform("reveal", in: runtime)
    }

    public func concealsSpoiler(at point: CGPoint) -> Bool { rustDeferredLayout ? rustPage?.hits("concealed", at: point) != nil : spoiler(at: point) != nil }

    var selectedPart: (element: Element, range: NSRange, text: LoomCopiedText)? {
        guard let range = selectedTextRange, let element = textSelection.element, let box = textBox(element), LoomTextSelectionRules.holds(range, length: box.string.length) else { return nil }
        return (element, range, box.copied)
    }

    @objc func copy(_ sender: Any?) {
        prepareInput(); if documentTextInput?.performCommand(#selector(copy(_:)), sender: sender) == true { return }
        if !copySelectedText(), let text = selectedText { LoomHostPasteboard.copy(text) }
    }
}

extension LoomPlatformView {
    var freezesWindowParticles: Bool {
        guard let window else { return true }
        return !window.isForeground || window.isMiniaturized || !(LoomFrameClock.assumeVisible || window.occlusionState.contains(.visible))
    }
}
