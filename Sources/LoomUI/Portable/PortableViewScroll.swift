#if LOOM_PORTABLE
import CLoomBridge
import Foundation
import LoomCore
import LoomNavigation

final class LoomViewScrolling {
    let replies = LoomScrollReplies()

    struct Watched {
        weak var element: Element?
        var offset: CGPoint?
    }

    var watched: [Watched] = []
    var generation = -1
    var isNotifying = false

    deinit {
        let pending = replies.detach()
        if !pending.isEmpty { DispatchQueue.main.async { for entry in pending { entry.finish(false) } } }
    }

    func pause() -> [(LoomScrollReplies.Entry, CGFloat)] {
        replies.entries.map { ($0, $0.scroll?.scrollOffset.y ?? .nan) }
    }

    func resume(_ paused: [(LoomScrollReplies.Entry, CGFloat)], now: Double) {
        for (entry, before) in paused {
            let frame = loom_scroll_install(entry.ticket, before, Double(entry.scroll?.scrollOffset.y ?? .nan), Double(entry.scroll?.maxScrollOffset ?? 0), 1, now)
            if frame.active { entry.frame = frame }
            else { replies.take(entry.ticket)?.finish(frame.landed) }
        }
    }
}

public extension LoomView {
    internal var scrollReplies: LoomScrollReplies { scrolling.replies }

    func animatedScrollOffset(of element: Element) -> CGFloat? {
        scrollReplies.entry(element) != nil ? element.scrollOffset.y : surface.glideOffset(of: element)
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
        let frame = loom_scroll_install(ticket, old, element.scrollOffset.y, element.maxScrollOffset,
                                        Double(window?.backingScaleFactor ?? LoomRevealRuntimePlan.defaultRasterScale), LoomHostMotion.now())
        if frame.apply { show(element, at: frame.offset, bottom: frame.bottom) }
        if frame.active {
            let entry = replies.listen(element, ticket, frame, completion)
            LoomHostMotion.requestFrame(in: window, reason: 78)
            landLater(entry)
        } else { completion?(frame.landed) }
        replaced?.finish(false)
    }

    private func landLater(_ entry: LoomScrollReplies.Entry) {
        LoomHostMotion.later(entry.frame.delay) { [weak self, weak entry] in
            guard let self, let entry, scrollReplies.entries.contains(where: { $0 === entry }) else { return }
            advanceMoves()
            if scrollReplies.entries.contains(where: { $0 === entry }) { landLater(entry) }
        }
    }

    internal func prepareScrollLookup() { updateIfPending() }

    func scrollFlight(of element: Element) -> (from: CGFloat, remaining: Double)? {
        guard let frame = scrollReplies.entry(element)?.frame, frame.offset == element.scrollOffset.y else { return nil }
        return (frame.offset, loom_scroll_displayed(frame.offset, 0, 0, frame.end, LoomHostMotion.now()).remaining)
    }

    func visualScrollOffset(of element: Element) -> CGPoint {
        surface.scrollOffsets(of: element)?.shown ?? element.scrollOffset
    }

    func restingScrollOffset(of element: Element) -> CGFloat {
        let offsets = surface.scrollOffsets(of: element), shown = offsets?.shown.y ?? element.scrollOffset.y
        if let goal = offsets?.goal { return goal }
        guard let frame = scrollReplies.entry(element)?.frame, frame.offset == shown else { return shown }
        return frame.goal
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
              let index = scrolling.watched.firstIndex(where: { $0.element === element }),
              let offset = scrolling.watched[index].offset, offset != element.scrollOffset else { return }
        scrolling.watched[index].offset = nil
    }

    var observesLiveScroll: Bool { !scrollObservers.live.isEmpty }

    func liveScrolled(_ element: Element, started: Bool, gesture: Bool = true) {
        if started { releaseHeldPositionForNavigation(element) }
        notifyGestureObservers(element, started: started, gesture: gesture)
    }

    @_spi(LoomDesktop) var followsScroll: Bool {
        if renderedTextState != nil || !mounted.isEmpty || !mountedLayers.isEmpty || !scrollObservers.entries.isEmpty { return true }
        let kinds = slots != nil || hostedLayers != nil ? runtime.document.memoized("kinds") { Set(runtime.document.nodes.map(\.kind)) } : []
        return kinds.contains(.media) || !nativeKinds.isDisjoint(with: kinds)
    }

    func advanceScrolling() {
        advanceMoves()
        reportScrolling()
        if renderedTextState?.hasScrolled == true { dropRenderedText() }
        followScrolling()
    }

    internal var scrollsTitles: ((Element) -> Bool)? { surface.scrollsTitles }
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
            case .scroll: element.contentSize.height > element.frame.height || (bounces && element.style.elastic != .none)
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

    private func advanceMoves() {
        let replies = scrollReplies
        guard !isUpdating, !replies.entries.isEmpty else { return }
        surface.wakeForReading()
        let now = LoomHostMotion.now()
        if hasPendingUpdate, replies.entries.contains(where: { now >= $0.frame.end }) { updateNow() }
        var ended: [(LoomScrollReplies.Entry, Bool)] = []
        for entry in replies.entries {
            let scroll = entry.scroll
            let frame = loom_scroll_jump_displacement(entry.ticket, Double(scroll?.scrollOffset.y ?? .nan), Double(scroll?.maxScrollOffset ?? 0), now)
            if frame.apply, let scroll { show(scroll, at: frame.offset, bottom: frame.bottom) }
            if frame.active { entry.frame = frame }
            else if let done = replies.take(entry.ticket) { ended.append((done, frame.landed)) }
        }
        if !replies.entries.isEmpty { LoomHostMotion.requestFrame(in: window, reason: 81) }
        for (entry, landed) in ended { entry.finish(landed) }
    }

    internal func watchScrolls() {
        guard scrolling.generation != runtime.scrollTargetGeneration else { return }
        scrolling.generation = runtime.scrollTargetGeneration
        var next: [LoomViewScrolling.Watched] = []
        let known = scrolling.watched
        runtime.root.forEachInSubtree { element in
            guard element.kind.isScroll else { return }
            next.append(known.first { $0.element === element } ?? .init(element: element, offset: element.scrollOffset))
        }
        scrolling.watched = next
    }

    internal func reportScrolling() {
        guard !scrollObservers.entries.isEmpty else { return }
        watchScrolls()
        var next = 0
        while next < scrolling.watched.count {
            let index = next
            next += 1
            guard let element = scrolling.watched[index].element, element.scrollOffset != scrolling.watched[index].offset else { continue }
            scrolling.watched[index].offset = element.scrollOffset
            let outer = (scrolling.isNotifying, isPlacingMinimalReveal)
            (scrolling.isNotifying, isPlacingMinimalReveal) = (true, outer.1 || runtime.pageSession?.movedByReveal(element) == true)
            defer { (scrolling.isNotifying, isPlacingMinimalReveal) = outer }
            notifyScrollObservers(element)
        }
    }
}
#endif
