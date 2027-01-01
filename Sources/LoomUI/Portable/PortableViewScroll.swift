#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

final class LoomViewScrolling {
    let replies = LoomScrollReplies()

    typealias Watched = (link: ElementLink, offset: CGPoint?)
    var watched: [Watched] = []
    var generation = -1
    var jumpClockOffset: Double?

    deinit {
        let pending = replies.detach()
        if !pending.isEmpty { DispatchQueue.main.async { for entry in pending { entry.finish(false) } } }
    }
}

public extension LoomView {
    internal var scrollReplies: LoomScrollReplies { scrolling.replies }
    private var scrollJumpTime: Double? { scrollReplies.entries.isEmpty ? nil : scrolling.jumpClockOffset.map { LoomHostMotion.now() + $0 } ?? runtime.pageTime }

    func animatedScrollOffset(of element: Element) -> CGFloat? {
        scrollReplies.entry(element) != nil ? visualScrollOffset(of: element).y : surface.glideOffset(of: element)
    }

    var displayRate: Int? { nil }
    func isGliding(_ element: Element) -> Bool { surface.isGliding(element) }
    func isScrollTouched(_ element: Element) -> Bool { window != nil && surface.isScrollTouched(element) }

    func scroll(_ element: Element, toOffset y: CGFloat, position: LoomScrollPosition? = nil, animated: Bool, duration: Double = 0.35, timing: LoomTiming? = nil, completion: ((Bool) -> Void)? = nil) {
        surface.wakeForReading()
        updateIfPending()
        let old = element.scrollOffset.y
        let decision = runtime.scrollOrder(element, from: old, presented: old, to: y,
                                           animated: animated, duration: duration, timing: timing, reduced: Self.input.reducesMotion, row: position?.row)
        guard decision.accepted, !decision.ignore else { completion?(decision.accepted); return }
        releaseHeldPositionForNavigation(element)
        surface.stopGlide(of: element)
        let replies = scrollReplies, ticket = decision.ticket
        if decision.join { return replies.join(ticket, completion) }
        let replaced = replies.take(decision.replaced)
        show(element, at: decision.target, bottom: decision.bottom)
        guard ticket.number != 0 else {
            if position != nil { layOutScrolled() }
            replaced?.finish(false)
            completion?(true)
            return
        }
        layOutScrolled()
        let frame = runtime.scrollInstall(ticket, before: old, placed: element.scrollOffset.y, limit: element.maxScrollOffset,
                                          scale: Double(window?.backingScaleFactor ?? LoomRevealRuntimePlan.defaultRasterScale), now: scrollJumpTime ?? runtime.pageTime)
        if frame.apply { show(element, at: frame.offset, bottom: frame.bottom) }
        if frame.active {
            if replies.entries.isEmpty { scrolling.jumpClockOffset = frame.end > duration ? frame.end - duration - LoomHostMotion.now() : nil }
            runtime.scrollReplies = replies
            runtime.dirty = true
            LoomHostMotion.requestFrame(in: window, reason: 78)
            landLater(replies.listen(element, ticket, completion), at: frame.end, by: LoomHostMotion.now() + frame.delay)
        } else { completion?(frame.landed) }
        replaced?.finish(false)
    }

    private func landLater(_ entry: LoomScrollReplies.Entry, at end: Double, by deadline: Double) {
        LoomHostMotion.later(deadline - LoomHostMotion.now()) { [weak self, weak entry] in
            guard let self, let entry, scrollReplies.entries.contains(where: { $0 === entry }) else { return }
            if deadline - LoomHostMotion.now() > 0.05 { return landLater(entry, at: end, by: deadline) }
            if let scroll = entry.scroll, let flight = runtime.scrollFlight(scroll) {
                let ends = runtime.pageTime + flight.remaining
                if flight.remaining > 0, ends > end + 0.001 { return landLater(entry, at: ends, by: LoomHostMotion.now() + flight.remaining + 0.05) }
                runtime.scrollInstall(entry.ticket, before: flight.shown, placed: flight.shown, limit: scroll.maxScrollOffset, scale: 1, now: -end)
                runtime.dirty = true
            }
            updateNow()
            scrollReplies.take(entry.ticket)?.finish(entry.landed == true)
        }
    }

    internal func prepareScrollLookup() { updateIfPending() }

    func scrollFlight(of element: Element) -> (from: CGFloat, remaining: Double)? {
        guard scrollReplies.entry(element) != nil, let flight = runtime.scrollFlight(element), flight.shown == visualScrollOffset(of: element).y else { return nil }
        return (flight.shown, flight.remaining)
    }

    func visualScrollOffset(of element: Element) -> CGPoint {
        surface.scrollOffsets(of: element)?.shown ?? element.scrollOffset
    }

    func restingScrollOffset(of element: Element) -> CGFloat {
        let offsets = surface.scrollOffsets(of: element), shown = offsets?.shown.y ?? element.scrollOffset.y
        if scrollReplies.entry(element) != nil, let flight = runtime.scrollFlight(element), flight.shown == shown { return flight.goal }
        return offsets?.goal ?? shown
    }

    func scrollByUser(_ element: Element, by dy: CGFloat) {
        guard runtime.ownsScroll(element) else { return }
        cancelPendingMinimalReveal()
        surface.wakeForReading()
        if dy != 0 { preservePendingScroll(element) }
        surface.stopGlide(of: element)
        let from = element.scrollOffset.y
        let decision = runtime.scrollOrder(element, from: from, presented: from, to: dy, animated: false, duration: 0, timing: nil, relative: true)
        guard decision.accepted else { return }
        releaseHeldPositionForNavigation(element)
        show(element, at: decision.target, bottom: decision.bottom)
        scrollReplies.take(decision.replaced)?.finish(false)
    }

    internal func prepareScrollObservation() {
        surface.wakeForReading()
        (scrolling.watched, scrolling.generation) = ([], -1)
        if committed { watchScrolls() }
    }

    func userScrolled() { pendingReveal = nil }

    @_spi(LoomDesktop) func preservePendingScroll(_ element: Element) {
        guard !scrollObservers.entries.isEmpty,
              let index = scrolling.watched.firstIndex(where: { $0.link.element === element }),
              let offset = scrolling.watched[index].offset, offset != element.scrollOffset else { return }
        scrolling.watched[index].offset = nil
    }

    var observesLiveScroll: Bool { !scrollObservers.live.isEmpty }

    func liveScrolled(_ element: Element, started: Bool, gesture: Bool = true) {
        if started { releaseHeldPositionForNavigation(element) }
        notifyGestureObservers(element, started: started, gesture: gesture)
    }

    @_spi(LoomDesktop) var followsScroll: Bool {
        if !scrollReplies.entries.isEmpty { return false }
        if renderedTextState != nil || !mounted.isEmpty || !mountedLayers.isEmpty || !scrollObservers.entries.isEmpty { return true }
        return (slots != nil || hostedLayers != nil) && (runtime.document.has(.media) || nativeKinds.contains(where: runtime.document.has))
    }

    func advanceScrolling() {
        if !isUpdating, let time = scrollJumpTime {
            if (surface as? LoomScrollSurface)?.advanceScroll(at: time) == true { mountMedia(collecting: true) }
            surface.wakeForReading()
            for landed in [false, true] { scrollReplies.finish(landed: landed) }
        }
        reportScrolling()
        if renderedTextState?.hasScrolled == true { dropRenderedText() }
        followScrolling()
    }

    internal func layOutHeldChanges() { updateNow() }
    internal func applyScroll(_ pager: Element) { LoomHostMotion.requestFrame(in: window, reason: 79) }
    internal func endGlide(of pager: Element) -> CGFloat? {
        surface.stopGlide(of: pager)
        return pager.takeRevealAnimation() ?? pager.scrollOffset.x
    }

    func takesUnconsumedWheel(_ event: LoomInputEvent) -> Bool {
        guard onUnconsumedScrollWheel != nil, shouldScroll?(event) != false, !holdsWheel(event) else { return false }
        return passesWheel(event)
    }

    @_spi(LoomDesktop) func holdsWheel(_ event: LoomInputEvent) -> Bool {
        let bounces = event.hasPreciseScrollingDeltas && !event.eventPhase.isEmpty && scrollElasticity != .none
        return hosted.hit(convert(event.locationInWindow, from: nil)) { element in
            switch element.kind {
            case .scroll: element.contentSize.height > element.frame.height || (bounces && !element.style.inelastic)
            case .hscroll: !element.isPager && element.contentSize.width > element.frame.width
                && element.takesStripWheel(dx: event.scrollingDeltaX, dy: event.scrollingDeltaY, precise: event.hasPreciseScrollingDeltas, phaseIsEmpty: event.eventPhase.isEmpty)
            default: false
            }
        } != nil
    }

    internal func dropScrolling() {
        releaseHeldPositionForNavigation()
        scrollIndex.reset()
        (scrolling.watched, scrolling.generation) = ([], -1)
    }

    private func show(_ element: Element, at y: CGFloat, bottom: Bool) {
        guard element.scrollOffset.y != y else { return }
        if !scrollObservers.entries.isEmpty { watchScrolls() }
        element.scrollPosition = y
        element.sticksToBottom = bottom
        needsLayout = true
        LoomHostMotion.requestFrame(in: window, reason: 80)
    }

    internal func watchScrolls() {
        guard scrolling.generation != runtime.scrollTargetGeneration else { return }
        scrolling.generation = runtime.scrollTargetGeneration
        let known = scrolling.watched
        scrolling.watched = []
        runtime.root.forEachInSubtree { element in
            guard element.kind.isScroll else { return }
            scrolling.watched.append(known.first { $0.link.element === element } ?? (element.link, element.scrollOffset))
        }
    }

    internal func reportScrolling() {
        guard !scrollObservers.entries.isEmpty else { return }
        watchScrolls()
        var next = 0
        while next < scrolling.watched.count {
            let index = next
            next += 1
            guard let element = scrolling.watched[index].link.element, element.scrollOffset != scrolling.watched[index].offset else { continue }
            scrolling.watched[index].offset = element.scrollOffset
            let outer = isPlacingMinimalReveal
            isPlacingMinimalReveal = outer || runtime.pageSession?.movedByReveal(element) == true
            defer { isPlacingMinimalReveal = outer }
            notifyScrollObservers(element)
        }
    }
}
#endif
