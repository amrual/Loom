import CLoomBridge
import Foundation
import LoomCore

final class LoomLayerScrollMotion {
    static var holdsGestureRate = ProcessInfo.processInfo.environment["LOOM_GESTURE_RATE"] != "0"

    private(set) weak var view: LoomView?
    private var stopFrames: (() -> Void)?
    private weak var hovered: ScrollLayer?
    private var pageThumbHeld = false
    weak var touchedScroll: Element?, movedUnderPointer: Element?
    private(set) weak var moving: Element?
    private(set) weak var gliding: Element?
    private(set) var path: [Double] = []
    private var due = Double.infinity, dueWork: DispatchWorkItem?, applied = 0.0
    var now: (() -> TimeInterval)?
    var scheduleLiveEndWork: (Double, DispatchWorkItem) -> Void = {
        DispatchQueue.main.asyncAfter(deadline: .now() + $0, execute: $1)
    }

    private var record = [UInt8]("LPN1".utf8) + [UInt8](repeating: 0, count: 136), answer: [UInt8] = [], heard = false

    init(view: LoomView) { self.view = view }

    deinit {
        stopFrames?()
        dueWork?.cancel()
    }

    var isMoving: Bool { stopFrames != nil }
    private var time: TimeInterval { now?() ?? LoomHostClock.now }
    var glideTime: TimeInterval { now?() ?? max(LoomHostClock.now, view?.frameClock?.frameTarget ?? 0) }

    func wheel(_ event: LoomInputEvent, at p: CGPoint, scrolling target: Element?) -> Bool {
        defer { refreshHover() }
        guard let view else { return false }
        let forced = target.flatMap { view.rustPage?.instance(of: $0) }
        guard let page = view.rustPage, page.isLive, target == nil || forced != nil else {
            guard let target else { return false }
            view.scrollByUser(target, by: -event.scrollingDeltaY * (event.hasPreciseScrollingDeltas ? 1 : 24))
            return true
        }
        let phase = event.eventPhase, momentum = event.eventMomentum, precise = event.hasPreciseScrollingDeltas
        let bounces = view.scrollElasticity != .none
        if page.hasJumps, momentum.isEmpty, phase.isEmpty || !phase.isDisjoint(with: [.began, .mayBegin]),
           let e = target ?? view.layerScrollTarget(at: p, bouncing: precise && !phase.isEmpty && bounces) { view.catchNavigation(e) }
        page.flushPendingSync()
        let raw = event.rawScrollDelta
        let flags: UInt8 = (precise ? 1 : 0) | (view.canDeferToFrames ? 2 : 0) | (Self.holdsGestureRate ? 4 : 0) | (bounces ? 8 : 0)
        var bytes: [UInt8] = []
        swap(&bytes, &record)
        var end = begin(3, flags, at: time, view, page, &bytes)
        put(UInt64(truncatingIfNeeded: phase.rawValue), 1, &bytes, &end)
        put(UInt64(truncatingIfNeeded: momentum.rawValue), 1, &bytes, &end)
        put(UInt64(truncatingIfNeeded: raw.count), 4, &bytes, &end)
        put(forced, &bytes, &end)
        put(Double(p.x), &bytes, &end)
        put(Double(p.y), &bytes, &end)
        put(Double(event.scrollingDeltaX), &bytes, &end)
        put(Double(event.scrollingDeltaY), &bytes, &end)
        put(Double(raw.x), &bytes, &end)
        put(Double(raw.y), &bytes, &end)
        put(event.timestamp, &bytes, &end)
        put(applied, &bytes, &end)
        let starts = !phase.isDisjoint(with: [.ended, .cancelled]) || isMoving && momentum.isEmpty && (!precise || phase.isEmpty)
        put(now == nil && starts ? Double(view.screenRate ?? LoomView.mainScreenRate) : -1, &bytes, &end)
        swap(&bytes, &record)
        return send(end, to: page, inFrame: false)
    }

    private func begin(_ kind: UInt8, _ flags: UInt8, at time: TimeInterval, _ view: LoomView, _ page: LoomRustPage, _ bytes: inout [UInt8]) -> Int {
        let clock = view.frameClock, slide = page.scrollSlide
        var end = 4
        put(UInt64(kind), 1, &bytes, &end)
        put(UInt64(flags | (now == nil ? 0 : 16) | (heard ? 32 : 0) | (clock?.isLinkPeriod == true ? 64 : 0)), 1, &bytes, &end)
        put(slide.scroll, &bytes, &end)
        put(time, &bytes, &end)
        put(clock?.frameTarget ?? 0, &bytes, &end)
        put(clock?.framePeriod ?? 0, &bytes, &end)
        put(Double(clock?.rateDivisor ?? 0), &bytes, &end)
        put(Double(max(1, view.renderer.scale)), &bytes, &end)
        put(slide.distance, &bytes, &end)
        return end
    }

    private func put(_ bits: UInt64, _ size: Int, _ bytes: inout [UInt8], _ end: inout Int) {
        for index in 0 ..< size { bytes[end + index] = UInt8(truncatingIfNeeded: bits >> (8 * index)) }
        end += size
    }

    private func put(_ instance: Int?, _ bytes: inout [UInt8], _ end: inout Int) { put(instance.map { UInt64($0) } ?? UInt64(UInt32.max), 4, &bytes, &end) }
    private func put(_ number: Double, _ bytes: inout [UInt8], _ end: inout Int) { put(number.bitPattern, 8, &bytes, &end) }

    func tick(_: Double) { frame(at: time) }

    private func frame(at time: TimeInterval) {
        defer { refreshHover() }
        guard let view, let page = view.rustPage, page.isLive else { return stop() }
        var bytes: [UInt8] = []
        swap(&bytes, &record)
        let end = begin(10, 0, at: time, view, page, &bytes)
        swap(&bytes, &record)
        _ = send(end, to: page, inFrame: true)
    }

    private func send(_ length: Int, to rows: LoomRustPage, inFrame: Bool) -> Bool {
        guard let view, let page = rows.handle else { return false }
        let result = page.use { loom_page_input($0, record, length) }
        guard result.state == LOOM_BRIDGE_DONE else {
            heard = false
            return false
        }
        guard result.length > 0 else { return true }
        heard = false
        defer { _ = loom_bridge_free(result.id) }
        if answer.count < result.length { answer = [UInt8](repeating: 0, count: max(result.length, 256)) }
        guard loom_bridge_read(result.id, &answer, result.length) else { return false }
        var reader = LoomRustReader(answer, count: result.length)
        guard let consumed = reader.byte(), let flags = reader.byte(), let due = reader.double(),
              let touched = reader.integer(4), let events = reader.count() else { return false }
        var live = reader, starts = false
        for _ in 0..<events {
            guard reader.integer(4) != nil, let kind = reader.byte() else { return false }
            starts = starts || kind & 1 != 0
        }
        guard let moves = reader.count() else { return false }
        var moved = reader
        guard reader.slice(moves * 13) != nil else { return false }
        heard = true
        let previous = moving
        if flags & 6 == 0 {
            (moving, gliding) = (nil, nil)
            path.removeAll(keepingCapacity: true)
            if moves == 0, let dropped = previous, dropped.overscroll != 0 {
                view.releaseHeldPositionForNavigation(dropped)
                dropped.settleScroll(at: dropped.scrollPosition - dropped.overscroll)
            }
        } else if flags & 32 == 0, let instance = reader.integer(4) {
            moving = rows.scrollElement(Int(instance))
            gliding = flags & 4 != 0 ? moving : nil
            path.removeAll(keepingCapacity: true)
            while let value = reader.double() { path.append(value) }
        }
        LoomTraceClock.glideActive = gliding != nil
        if flags & 16 != 0 || touched == UInt64(UInt32.max) { touchedScroll = rows.scrollElement(Int(touched)) }
        func report() {
            for _ in 0..<events {
                guard let instance = live.integer(4), let kind = live.byte(), let e = rows.scrollElement(Int(instance)) else { continue }
                view.notifyLiveScroll(e, started: kind & 1 != 0, gesture: kind & 2 != 0)
            }
        }
        func move() {
            if moves > 0 { view.restSwiftScrolls() }
            for _ in 0..<moves {
                guard let instance = moved.integer(4), let offset = moved.double(), let user = moved.byte(), let e = rows.scrollElement(Int(instance)) else { continue }
                if offset < 0 || offset > Double(e.maxScrollOffset) { e.elasticOffsets = true }
                e.settleScroll(at: CGFloat(offset))
                view.scrollMotionStep = true
                view.applyScroll(e)
                view.scrollMotionStep = false
                if user != 0 {
                    rows.cancelRevealFlash()
                    view.cancelPendingMinimalReveal()
                }
                movedUnderPointer = e
                view.scrollBar(of: e)?.flashIndicator()
            }
        }
        func apply() {
            if starts { report() }
            move()
            if !starts { report() }
        }
        if inFrame {
            LoomFrameCommit.tick(active: moves > 0, apply)
        } else if events > 0 || moves > 0 {
            let clock = view.frameClock, started = moves > 0 && clock?.paces == true ? LoomHostClock.now : 0
            LoomFrameCommit.frame(bracket: moves > 0, apply)
            if started > 0 { clock?.noteWork(LoomHostClock.now - started) }
        }
        if events > 0 || moves > 0 { applied = time }
        if flags & 8 != 0 { view.renderer.updatePostponedImages() }
        if flags & 1 == 0 { stop() }
        else if stopFrames == nil { stopFrames = view.loomScrollFrames { [weak self] dt in self?.tick(dt) } }
        schedule(due)
        return consumed != 0
    }

    private func stop() {
        heard = false
        stopFrames?()
        stopFrames = nil
    }

    private func schedule(_ next: TimeInterval) {
        guard next != due else { return }
        dueWork?.cancel()
        (due, dueWork) = (next, nil)
        guard next.isFinite else { return }
        let work = DispatchWorkItem { [weak self] in
            guard let self else { return }
            due = .infinity
            frame(at: max(time, next))
        }
        dueWork = work
        scheduleLiveEndWork(max(0, next - time), work)
    }

    private func refreshHover() {
        guard let e = movedUnderPointer else { return }
        movedUnderPointer = nil; view?.refreshHover(scrolled: e)
    }

    func release(_ e: Element) {
        guard moving === e else { return }
        heard = false
        (moving, gliding) = (nil, nil)
        LoomTraceClock.glideActive = false
    }

    func yieldTouch() { touchedScroll = nil }

    func hover(bar: Int?) {
        guard !pageThumbHeld else { return }
        let target = view?.rustPage?.scrollBar(at: bar)
        guard hovered !== target else { return }
        hovered?.setIndicatorExpanded(false); target?.setIndicatorExpanded(true)
        hovered = target
    }

    func trackPageThumb(phase: Int) {
        let bar = view?.rustPage?.barUnderPointer ?? nil
        if phase == 0 || phase == 28 { hover(bar: bar); pageThumbHeld = true }
        if phase == 1 || phase == 7 {
            pageThumbHeld = false; hovered?.flashIndicator()
            hover(bar: phase == 7 ? nil : bar)
        } else { hovered?.showIndicator() }
    }

    func keyDown(_ event: LoomInputEvent) -> Bool {
        guard let view, let name = LoomKeyNames.navigation(event.keyCode), let e = view.layerScrollTarget(at: nil),
              let step = LoomFocusedControlKey.scrollStep(for: name, back: event.eventModifiers.contains(.shift), page: e.pageDistance) else { return false }
        view.restSwiftScrolls()
        view.scroll(e, toOffset: e.clampedScrollOffset(e.scrollPosition + step), animated: !event.isARepeat)
        view.scrollBar(of: e)?.flashIndicator()
        return true
    }
}

extension LoomView {
    var rustScrollSurface: Bool { rustDeferredLayout || rustPage?.isLive == true }
    func scrollBar(of e: Element) -> ScrollLayer? {
        rustPage.flatMap { $0.isLive ? $0.scrollBars.bar(of: e) : nil }
    }
    var layerScrollMotion: LoomLayerScrollMotion {
        if let m = layerScroll { return m }
        let m = LoomLayerScrollMotion(view: self); layerScroll = m
        return m
    }

    @_spi(LoomBench) public func setGlideReplayClock(_ clock: (() -> TimeInterval)?) { layerScrollMotion.now = clock }
    @_spi(LoomBench) public func stepGlideReplay(_ interval: TimeInterval) { layerScrollMotion.tick(interval) }

    public static var glideAnimationKey: String { LoomRowMotionRuntimePlan.glideKey }

    public func glidePath(of e: Element) -> LoomGlidePath? {
        rustPage.flatMap { $0.isLive ? LoomRowPins.flightPath(of: e, page: $0) : nil }
    }

    func layerScrollTarget(at p: CGPoint?, bouncing: Bool = false) -> Element? {
        if let page = rustPage, page.isLive { return page.wheelHit(p, horizontal: false, bouncing: bouncing) }
        guard p == nil else { return nil }
        return LoomFocusTraversal.firstScroll(in: runtime.root) { !$0.style.hidden } matches: { $0.kind == .scroll && $0.rendered && $0.maxScrollOffset > 0 }
    }

    public func isScrollTouched(_ e: Element) -> Bool { layerScroll?.touchedScroll === e }

    func didAutoscroll(_ e: Element) {
        scrollBar(of: e)?.flashIndicator()
    }

    func notifyLiveScroll(_ e: Element, started: Bool, gesture: Bool = true) {
        notifyGestureObservers(e, started: started, gesture: gesture)
        reportLiveScroll(e, started: started)
    }
}
