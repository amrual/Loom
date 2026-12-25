#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

final class LoomViewScrolling {
    struct Move {
        weak var scroll: Element?
        var from: CGFloat
        var to: CGFloat
        var shown: CGFloat
        var start: Double
        var duration: Double
        var progress: (Double) -> Double
        let endsAtBottom: Bool
        var completions: [(Bool) -> Void]

        var end: Double { start + duration }

        mutating func followEnd(of scroll: Element, now: Double) {
            guard endsAtBottom, to != scroll.maxScrollOffset else { return }
            let paused = LoomPausedScroll(scroll, endsAtBottom: true, target: to, end: end), curve = LoomTimingCurve(.named("easeOut"))
            (from, to) = (shown, paused.destination)
            guard case let .fly(_, rest) = paused.next(at: now) else { return }
            (start, duration, progress) = (now, rest, { curve.value(at: $0 / rest) })
        }

        func finish(_ landed: Bool) {
            for completion in completions { completion(landed) }
        }
    }

    struct Watched {
        weak var element: Element?
        var offset: CGPoint
    }

    struct Held {
        weak var scroll: Element?
        var row: LoomHeldRow
        var once = false
    }

    var moves: [Move] = []
    var held: [Held] = []
    var watched: [Watched] = []
    var generation = -1
    var observers: [LoomScrollObserverRegistry.Entry] = []
    var nextObserver = 0
    var isNotifying = false
    var ids = LoomScrollIndex()
    var liveObservers: [(id: Int, observer: (Element, Bool) -> Void)] = []

    deinit {
        guard moves.contains(where: { !$0.completions.isEmpty }) else { return }
        let moves = moves
        DispatchQueue.main.async { for move in moves { move.finish(false) } }
    }

    func index(of element: Element) -> Int? {
        moves.firstIndex { $0.scroll === element }
    }

    func pause() -> () -> Void {
        let paused = moves.compactMap { move in move.scroll.flatMap { $0.scrollOffset.y == move.shown ? $0 : nil } }
        return { [weak self] in for scroll in paused { self?.follow(scroll) } }
    }

    private func follow(_ scroll: Element) {
        guard let index = index(of: scroll) else { return }
        let offset = scroll.scrollOffset.y, shift = offset - moves[index].shown
        moves[index].shown = offset
        guard shift > 0 || offset < scroll.maxScrollOffset else { return }
        moves[index].from += shift
        moves[index].to += shift
    }

    func rest(_ scroll: Element, at target: CGFloat) -> CGFloat {
        guard let index = index(of: scroll), moves[index].shown == scroll.scrollOffset.y else { return target }
        let shift = target - moves[index].to
        moves[index].from += shift
        moves[index].to = target
        moves[index].shown = min(max(0, moves[index].shown + shift), scroll.maxScrollOffset)
        return moves[index].shown
    }
}

public extension LoomView {
    static var interfaceRightToLeft: Bool { LoomNavigationStage.rightToLeft }

    func firstScroll() -> Element? {
        updateIfPending()
        func visit(_ element: Element) -> Element? {
            if element.kind == .scroll { return element }
            for child in element.children where element.hostsChosenAlternative(child) {
                if let scroll = visit(child) { return scroll }
            }
            return nil
        }
        return visit(runtime.root)
    }

    func overscroll(of element: Element) -> CGFloat { element.overscrollY }
    func animatedScrollOffset(of element: Element) -> CGFloat? {
        scrolling.index(of: element) != nil || isGliding(element) ? element.scrollOffset.y : nil
    }

    var displayRate: Int? { nil }
    func isGliding(_ element: Element) -> Bool { surface.isGliding(element) }
    func isScrollTouched(_ element: Element) -> Bool { window != nil && surface.isScrollTouched(element) }
    func scrollElement(id: String) -> Element? { scrolling.ids.scroll(id: id, in: runtime, committed: committed) }

    func scroll(_ element: Element, toOffset y: CGFloat, animated: Bool, duration: Double = 0.35, timing: LoomTiming? = nil, completion: ((Bool) -> Void)? = nil) {
        updateIfPending()
        let target = LoomScrollNavigationPlan.clampedTarget(y, maxOffset: element.maxScrollOffset), animated = animated && duration > 0 && !LoomView.input.reducesMotion
        if LoomScrollNavigationPlan.shouldIgnoreUnanimatedOverscroll(animated: animated, overscrollY: element.overscrollY, currentOffset: element.scrollOffset.y, target: target, maxOffset: element.maxScrollOffset) {
            completion?(true)
            return
        }
        release(element)
        surface.stopGlide(of: element)
        let from = element.scrollOffset.y, active = scrolling.index(of: element)
        if animated, let index = active, scrolling.moves[index].shown == from, scrolling.moves[index].to == target {
            if let completion { scrolling.moves[index].completions.append(completion) }
            return
        }
        let replaced = active.map { scrolling.moves.remove(at: $0) }
        guard animated, !LoomScrollNavigationPlan.isSettled(from, target: target) else {
            show(element, at: target)
            replaced?.finish(false)
            return completion?(true) ?? ()
        }
        let curve = timing.map(LoomTimingCurve.init), spring = LoomScrollNavigationPlan.spring(duration: duration)
        let viewport = element.frame.height
        let plan = LoomScrollNavigationPlan.plan(oldOffset: from, presentedOffset: from, target: target, viewportHeight: viewport, maxOffset: element.maxScrollOffset,
                                                 replacing: replaced != nil, contentPositionY: -from, duration: duration, now: LoomHostMotion.now())
        show(element, at: target)
        layOutScrolled()
        let far = plan.resolvedAfterSettle(presentedOffset: from, settledOffset: element.scrollOffset.y, viewportHeight: viewport)
        fly(element, from: plan.startPosition(far: far), to: -target, endsAtBottom: plan.isBottomTarget, duration: duration,
            progress: { time in curve?.value(at: time / duration) ?? spring.progress(at: time) }, completions: completion.map { [$0] } ?? [])
        replaced?.finish(false)
    }

    internal func fly(_ element: Element, from start: CGFloat, to end: CGFloat, endsAtBottom: Bool, duration: Double, progress: @escaping (Double) -> Double, completions: [(Bool) -> Void] = []) {
        let displacement = LoomScrollNavigationPlan.displacement(from: start, to: end, contentsScale: window?.backingScaleFactor ?? LoomRevealRuntimePlan.defaultRasterScale)
        let target = element.scrollOffset.y, now = LoomHostMotion.now()
        show(element, at: element.reachableOffset(target - displacement))
        scrolling.moves.append(LoomViewScrolling.Move(scroll: element, from: target - displacement, to: target, shown: element.scrollOffset.y, start: now, duration: duration,
                                                      progress: progress, endsAtBottom: endsAtBottom, completions: completions))
        surface.session.pausesScrolling = { [weak scrolling] in scrolling?.pause() }
        LoomHostMotion.requestFrame()
        landLater(element, at: now + duration)
    }

    private func landLater(_ element: Element, at end: Double) {
        LoomHostMotion.later(LoomScrollNavigationPlan.flightRemaining(end: end, now: LoomHostMotion.now()) + LoomScrollNavigationPlan.trailPadding) { [weak self, weak element] in
            func flies() -> Bool { self?.scrolling.moves.contains { $0.scroll === element && abs($0.end - end) < 0.001 } == true }
            guard let self, let element, flies() else { return }
            advanceMoves()
            if flies() { landLater(element, at: end) }
        }
    }

    @discardableResult
    func scroll(id: String, toOffset y: CGFloat, animated: Bool, duration: Double = 0.35, timing: LoomTiming? = nil, completion: ((Bool) -> Void)? = nil) -> Bool {
        updateIfPending()
        guard let element = element(id: id), element.kind == .scroll else { return false }
        scroll(element, toOffset: y, animated: animated, duration: duration, timing: timing, completion: completion)
        return true
    }

    func scrollFlight(of element: Element) -> (from: CGFloat, remaining: Double)? {
        guard let index = scrolling.index(of: element) else { return nil }
        let move = scrolling.moves[index]
        guard move.shown == element.scrollOffset.y else { return nil }
        return (move.shown, LoomScrollNavigationPlan.flightRemaining(end: move.start + move.duration, now: LoomHostMotion.now()))
    }

    func visualScrollOffset(of element: Element) -> CGPoint { element.scrollOffset }
    func restingScrollOffset(of element: Element) -> CGFloat {
        guard let index = scrolling.index(of: element), scrolling.moves[index].shown == element.scrollOffset.y else { return element.scrollOffset.y }
        return scrolling.moves[index].to
    }

    func scroll(_ element: Element, by dy: CGFloat) { scrollByUser(element, by: dy) }

    func scrollByUser(_ element: Element, by dy: CGFloat) {
        cancelPendingMinimalReveal()
        surface.stopGlide(of: element)
        let stopped = scrolling.index(of: element).map { scrolling.moves.remove(at: $0) }
        release(element)
        show(element, at: LoomScrollNavigationPlan.clampedTarget(element.scrollOffset.y + dy, maxOffset: element.maxScrollOffset))
        stopped?.finish(false)
    }

    @discardableResult
    func addScrollObserver(strips: Bool = false, _ observer: @escaping (Element) -> Void) -> Int {
        if scrolling.observers.isEmpty {
            (scrolling.watched, scrolling.generation) = ([], -1)
            if committed { watchScrolls() }
        }
        return LoomScrollObserverRegistry.add(nextId: &scrolling.nextObserver, observers: &scrolling.observers, strips: strips, observer: observer)
    }

    @discardableResult
    func addLiveScrollObserver(_ observer: @escaping (Element, Bool) -> Void) -> Int {
        scrolling.nextObserver += 1
        scrolling.liveObservers.append((scrolling.nextObserver, observer))
        return scrolling.nextObserver
    }

    func removeLiveScrollObserver(_ id: Int) { scrolling.liveObservers.removeAll { $0.id == id } }

    func userScrolled() { pendingReveal = nil }

    var observesLiveScroll: Bool { !scrolling.liveObservers.isEmpty }

    func liveScrolled(_ element: Element, started: Bool, gesture: Bool = true) {
        if started { release(element) }
        guard gesture else { return }
        for (_, observer) in scrolling.liveObservers { observer(element, started) }
    }

    func removeScrollObserver(_ id: Int) { LoomScrollObserverRegistry.remove(id: id, from: &scrolling.observers) }

    func advanceScrolling() {
        advanceMoves()
        reportScrolling()
        if renderedTextState?.hasScrolled == true { dropRenderedText() }
        followScrolling()
    }

    var pagerBlocksSwipeBack: Bool { runtime.hasPagers && runtime.root.holdsTurnedPager(isRendered: isRendered) }

    func ownsHorizontalSwipe(atWindowPoint point: CGPoint, edgeZone: (CGFloat) -> CGFloat) -> Bool {
        let local = convert(point, from: nil)
        return holdsHorizontalSwipe(revealIsOpen: false, scrollsTitles: nil, edgeZone: edgeZone) { hosted.hit(local, where: $0).map { ($0.element, $0.local) } }
    }

    func takesUnconsumedWheel(_ event: LoomInputEvent) -> Bool {
        guard let onUnconsumedScrollWheel, shouldScroll?(event) != false, !holdsWheel(event) else { return false }
        return onUnconsumedScrollWheel(event)
    }

    @_spi(LoomDesktop) func holdsWheel(_ event: LoomInputEvent) -> Bool {
        let bounces = event.hasPreciseScrollingDeltas && !event.eventPhase.isEmpty && scrollElasticity != .none
        let isHorizontal = abs(event.scrollingDeltaX) > abs(event.scrollingDeltaY)
        return hosted.hit(convert(event.locationInWindow, from: nil)) { element in
            switch element.kind {
            case .scroll: element.contentSize.height > element.frame.height || (bounces && element.style.elastic != .none)
            case .hscroll: !element.isPager && element.contentSize.width > element.frame.width && (isHorizontal || !element.style.stripWheel)
            default: false
            }
        } != nil
    }

    internal func dropScrolling() {
        scrolling.held = []
        scrolling.ids.reset()
        let moves = scrolling.moves
        (scrolling.moves, scrolling.watched, scrolling.generation) = ([], [], -1)
        for move in moves { move.finish(false) }
    }

    private func release(_ element: Element) { scrolling.held.removeAll { $0.scroll === element } }

    private func show(_ element: Element, at y: CGFloat) {
        guard element.scrollOffset.y != y else { return }
        if !scrolling.observers.isEmpty { watchScrolls() }
        element.scrollOffset.y = y
        element.sticksToBottom = y >= element.maxScrollOffset - 0.5
        needsLayout = true
        LoomHostMotion.requestFrame()
    }

    private func advanceMoves() {
        guard !scrolling.moves.isEmpty else { return }
        let now = LoomHostMotion.now()
        if hasPendingUpdate, scrolling.moves.contains(where: { now >= $0.end }) { updateNow() }
        let moves = scrolling.moves
        scrolling.moves = []
        var ended: [(LoomViewScrolling.Move, Bool)] = []
        for var move in moves {
            guard let scroll = move.scroll, scroll.scrollOffset.y == move.shown else {
                ended.append((move, false))
                continue
            }
            move.followEnd(of: scroll, now: now)
            let elapsed = max(0, now - move.start), done = now >= move.end
            show(scroll, at: min(max(0, done ? move.to : move.from + (move.to - move.from) * CGFloat(move.progress(elapsed))), scroll.maxScrollOffset))
            move.shown = scroll.scrollOffset.y
            if done {
                ended.append((move, LoomScrollNavigationPlan.isSettled(move.shown, target: move.to)))
            } else {
                scrolling.moves.append(move)
            }
        }
        if !scrolling.moves.isEmpty { LoomHostMotion.requestFrame() }
        for (move, finished) in ended { move.finish(finished) }
    }

    private func watchScrolls() {
        guard scrolling.generation != runtime.scrollTargetGeneration else { return }
        scrolling.generation = runtime.scrollTargetGeneration
        var next: [LoomViewScrolling.Watched] = []
        let known = scrolling.watched
        func watch(_ element: Element) {
            guard element.kind == .scroll || element.kind == .hscroll else { return }
            next.append(known.first { $0.element === element } ?? .init(element: element, offset: element.scrollOffset))
        }
        watch(runtime.root)
        runtime.root.forEachDescendant(watch)
        scrolling.watched = next
    }

    internal func reportScrolling() {
        guard !scrolling.observers.isEmpty else { return }
        watchScrolls()
        var next = 0
        while next < scrolling.watched.count {
            let index = next
            next += 1
            guard let element = scrolling.watched[index].element, element.scrollOffset != scrolling.watched[index].offset else { continue }
            scrolling.watched[index].offset = element.scrollOffset
            let outer = scrolling.isNotifying
            scrolling.isNotifying = true
            defer { scrolling.isNotifying = outer }
            for observer in scrolling.observers where element.kind == .scroll || observer.strips && !element.style.pager { observer.observer(element) }
        }
    }
}
#endif
