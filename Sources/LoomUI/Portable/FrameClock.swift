import CLoomBridge
import Foundation
import LoomCore
import LoomCoreAnimation

protocol LoomManualTicks: AnyObject {
    func tick()
}

final class LoomFrameClock {
    weak var view: LoomFrameHost?
    private weak var playback: LoomFramePlayback?
    private let registry = LoomFrameClockRegistry()
    private var link: LoomDisplayLink?
    private var timer: DispatchSourceTimer?
    private var stopObserving: (() -> Void)?
    private weak var observedWindow: LoomHostWindow?
    private var changesWindow = false
    private weak var animationLayer: LoomAnimatedLayer?
    private var animationsPaused = false
    private var batchesFrames = false
    private(set) var frames = 0
    private var pacer: LoomPacer = { var p = LoomPacer(); p.divisor = 1; p.recovery_delay = 2; p.changed_at = -.infinity; return p }()
    private(set) var paces = false
    private var extraWork: Double = 0
    private(set) var rateDivisor = 1
    private var pacingGeneration = -1
    private var nativeRate: Float = 60
    private var timerRate: Double = 0
    private(set) var frameTarget: Double = 0
    private(set) var framePeriod: Double = 0
    private(set) var isLinkPeriod = false

    #if DEBUG || LOOM_TEST_CLOCK
    private(set) var manual = false
    var manualTarget: Double? { manual ? frameTarget : nil }
    var manualTicks: LoomManualTicks?

    func useManualTime(period: TimeInterval) {
        stop()
        manual = true
        framePeriod = period
        isLinkPeriod = false
        frameTarget = 1
        visibilityOverride = true
        (view as? any LoomPageView)?.rowSession?.pauseFrames(for: 0)
        registry.resetLastTimestamps(to: frameTarget)
    }

    private(set) var driven = false

    func drive(period: TimeInterval, from start: TimeInterval) {
        useManualTime(period: period)
        driven = true
        frameTarget = start
        registry.resetLastTimestamps(to: start)
        syncBatching()
    }

    func advanceManual(to timestamp: TimeInterval) {
        deliver(timestamp)
        manualTicks?.tick()
    }
    #else
    var manualTarget: Double? { nil }
    #endif

    init(view: LoomFrameHost) {
        self.view = view
        playback = view as? LoomFramePlayback
        LoomFrameClock.clocks.removeAll { $0.clock == nil }
        LoomFrameClock.clocks.append(Reference(clock: self))
    }

    private struct Reference {
        weak var clock: LoomFrameClock?
    }

    private static var clocks: [Reference] = []
    private static let requestPatience = 0.1
    private var cancelRequest: (() -> Void)?
    private var requests = 0

    static func requestFrame() -> Bool {
        let clocks = LoomFrameClock.clocks.compactMap(\.clock)
        return clocks.contains { $0.cancelRequest != nil } || clocks.contains { $0.requestFrame() }
    }

    func requestFrame() -> Bool {
        if cancelRequest != nil { return true }
        guard view?.frameWindow != nil, isVisible else { return false }
        requests += 1
        let request = requests
        cancelRequest = add(maxFps: 0, fast: true) { [weak self] _ in self?.finishRequest() }
        DispatchQueue.main.asyncAfter(deadline: .now() + LoomFrameClock.requestPatience) { [weak self] in
            guard let self, self.cancelRequest != nil, self.requests == request else { return }
            self.finishRequest()
        }
        return true
    }

    private func finishRequest() {
        LoomFrameCommit.drainInFrame()
        endRequest()
    }

    private func endRequest() {
        let cancel = cancelRequest
        cancelRequest = nil
        cancel?()
    }

    deinit {
        #if DEBUG || LOOM_TEST_CLOCK
        driven = false
        #endif
        if cancelRequest != nil { DispatchQueue.main.async { LoomFrameCommit.drainInFrame() } }
        stop()
        stopObserving?()
    }

    static var benchRate: Int?

    var isRunning: Bool {
        #if DEBUG || LOOM_TEST_CLOCK
        if driven { return !registry.isEmpty }
        #endif
        return link != nil || timer != nil
    }
    var subscriberCount: Int { registry.count }

    func add(maxFps: Double, fast: Bool = false, untrusted: Bool = false, _ tick: @escaping (Double) -> Void) -> () -> Void {
        let id = registry.add(maxFps: maxFps, fast: fast, initialTimestamp: manualTarget, untrusted: untrusted, tick: tick)
        refresh()
        return { [weak self] in
            guard let self = self else { return }
            self.registry.remove(id)
            self.refresh()
        }
    }

    var visibilityOverride: Bool?
    static var assumeVisible = false

    var isVisible: Bool {
        if playback?.playbackActive == false { return false }
        return visibilityOverride ?? view?.showsFrames(ignoringOcclusion: LoomFrameClock.assumeVisible) ?? false
    }

    func pauseAnimationsWhenHidden(in layer: LoomAnimatedLayer?) {
        guard layer !== animationLayer else { return }
        if animationsPaused, let old = animationLayer { old.resumeAnimations() }
        animationsPaused = false
        animationLayer = layer
        refresh()
    }

    func refresh() {
        #if DEBUG || LOOM_TEST_CLOCK
        if manual {
            if driven { syncBatching() }
            return
        }
        #endif
        observe(changesWindow || (registry.isEmpty && animationLayer == nil) ? nil : view?.frameWindow)
        if registry.isEmpty && animationLayer == nil {
            if isRunning { stop() }
            return
        }
        let visible = isVisible
        if let layer = animationLayer, animationsPaused == visible {
            if visible { layer.resumeAnimations() } else { layer.pauseAnimations() }
            animationsPaused = !visible
        }
        let run = !registry.isEmpty && visible
        if !visible { (view as? any LoomPageView)?.rowSession?.pauseFrames(for: .infinity) }
        if run && !isRunning { start() } else if !run && isRunning { stop() } else if run, timer != nil { followScreen() }
        if run { updateRate() }
        syncBatching()
    }

    private func syncBatching() {
        let batches = isRunning && registry.wantsFast
        guard batches != batchesFrames else { return }
        batchesFrames = batches
        if batches { LoomFrameCommit.beginFrames() } else { LoomFrameCommit.endFrames() }
    }

    func windowWillChange() {
        changesWindow = true
        observe(nil)
    }

    func reattach() {
        changesWindow = false
        stop()
        refresh()
    }

    private func observe(_ window: LoomHostWindow?) {
        guard window !== observedWindow else { return }
        stopObserving?()
        observedWindow = window
        stopObserving = window.flatMap { window in view?.observeFrameWindow(window) { [weak self] in self?.refresh() } }
    }

    var ratePreference: LoomFrameRatePreference? { schedule.choice.preference }

    private var schedule: LoomClockSchedule {
        let screen = Float(view?.frameScreenRate.map { LoomFrameClock.benchRate ?? $0 } ?? 60)
        let rate: Double?
        switch LoomFramePacing.mode {
        case .auto: rate = nil
        case .native: rate = Double(LoomFramePacing.topRate)
        case let .fixed(value): rate = value
        }
        var interval = registry.shortestInterval
        return loom_clock_schedule(screen, LoomFramePacing.topRate, LoomFramePacing.pacedScreenRate, rate == nil, rate ?? 0,
                                   LoomFramePacing.systemCapped, pacer.divisor, registry.wantsFast, &interval, registry.isEmpty ? 0 : 1,
                                   LoomFramePacing.lowPower, false)
    }

    private func updateRate() {
        pacingGeneration = LoomFramePacing.generation
        let plan = schedule
        nativeRate = plan.nativeRate
        rateDivisor = Int(plan.divisor)
        paces = plan.pace
        if let link {
            link.setRate(plan.choice.preference)
        } else if let timer, plan.timer != timerRate {
            timerRate = plan.timer
            timer.schedule(deadline: .now() + 1 / timerRate, repeating: 1 / timerRate, leeway: .milliseconds(2))
        }
    }

    private func start() {
        registry.resetLastTimestamps(to: nil)
        (view as? any LoomPageView)?.rowSession?.pauseFrames(for: 0)
        LoomFramePacing.observeSystem()
        if LoomHostClock.now - pacer.last > 1 {
            (pacer.late, pacer.missed, pacer.overrun, pacer.overdue, pacer.hot) = (0, 0, 0, 0, 0)
            (pacer.observed, pacer.projected_run, pacer.recovery_count, pacer.recovery_warm) = (0, 0, 0, 0)
            (pacer.level, pacer.trend, pacer.peak) = (0, 0, 0)
        }
        pacer.last = 0
        extraWork = 0
        followScreen()
        if link == nil {
            let t = DispatchSource.makeTimerSource(queue: .main)
            t.setEventHandler { [weak self] in self?.timerStep() }
            t.resume()
            timer = t
        }
    }

    private func followScreen() {
        guard LoomFrameClock.benchRate == nil, let made = view?.makeDisplayLink({ [weak self] in self?.step($0) }) else { return }
        link = made
        timer?.cancel()
        (timer, timerRate) = (nil, 0)
    }

    private func stop() {
        link?.invalidate()
        link = nil
        timer?.cancel()
        timer = nil
        timerRate = 0
        syncBatching()
    }

    func step(_ tick: LoomFrameTick) {
        if pacingGeneration != LoomFramePacing.generation { updateRate() }
        framePeriod = tick.target - tick.timestamp
        isLinkPeriod = true
        guard paces || LoomFramePacing.probe != nil else {
            deliver(tick.target)
            return
        }
        let start = LoomHostClock.now
        deliver(tick.target)
        paced(timestamp: tick.timestamp, target: tick.target, start: start)
    }

    private func timerStep() {
        if pacingGeneration != LoomFramePacing.generation { updateRate() }
        let start = LoomHostClock.now
        framePeriod = timerRate > 0 ? 1 / timerRate : 0
        isLinkPeriod = false
        deliver(start)
        guard paces || LoomFramePacing.probe != nil, timerRate > 0 else { return }
        paced(timestamp: start, target: start + 1 / timerRate, start: start)
    }

    private static let pacingReasons = ["none", "projected", "hot", "late", "probe"]

    private var pacingReason: String {
        let reason = Int(pacer.reason)
        return reason < Self.pacingReasons.count ? Self.pacingReasons[reason] : "none"
    }

    private func paced(timestamp: Double, target: Double, start: Double) {
        let end = LoomHostClock.now
        let native = Double(max(1, nativeRate))
        if let probe = LoomFramePacing.probe {
            var sample = LoomFrameSample(timestamp: timestamp, target: target, start: start, end: end, nativeRate: native, divisor: rateDivisor)
            sample.reason = pacingReason
            sample.missedFrames = pacer.missed.nonzeroBitCount
            sample.overrunFrames = pacer.overrun.nonzeroBitCount
            sample.overdueFrames = pacer.overdue.nonzeroBitCount
            sample.hotFrames = UInt32(truncatingIfNeeded: pacer.hot).nonzeroBitCount
            sample.paced = paces
            sample.capped = LoomFramePacing.systemCapped
            probe(sample)
        }
        let work = end - start + extraWork
        extraWork = 0
        guard paces, link != nil || timer != nil else { return }
        let from = rateDivisor
        guard loom_pacer_step(&pacer, timestamp, target - timestamp, end, work, 1 / native) else { return }
        updateRate()
        LoomGlideTrace.log("frames divisor=\(from)->\(rateDivisor) reason=\(pacingReason) work=\(String(format: "%.2f", pacer.level * 1000))ms trend=\(String(format: "%+.3f", pacer.trend * 1000)) peak=\(String(format: "%.2f", pacer.peak * 1000))ms")
        #if DEBUG
        if rateDivisor > from {
            NSLog("loom.frames %.0f -> %.0f Hz (%@): work %.2f ms, trend %+.3f ms/frame, peak %.2f ms", native / Double(from), native / Double(rateDivisor), pacingReason, pacer.level * 1000, pacer.trend * 1000, pacer.peak * 1000)
        } else if rateDivisor < from {
            NSLog("loom.frames %.0f -> %.0f Hz after %.0f s of headroom", native / Double(from), native / Double(rateDivisor), pacer.recovery_delay)
        }
        #endif
    }

    func noteWork(_ seconds: Double) {
        if paces { extraWork += seconds }
    }

    func deliver(_ now: Double) {
        frames += 1
        frameTarget = now
        let previous = LoomFrameCommit.transaction
        if previous.targetTime == nil { LoomFrameCommit.transaction = LoomAnimationTransaction(targetTime: now) }
        defer { LoomFrameCommit.transaction = previous }
        let traced = LoomGlideTrace.enabled
        let began = traced ? LoomHostClock.now : 0
        var spent: [String] = []
        #if DEBUG || LOOM_TEST_CLOCK
        let ordered = manual
        #else
        let ordered = false
        #endif
        var joined = false
        registry.deliver(
            at: now,
            ordered: ordered,
            onSubscriberTick: { id, fast, run in
                if !fast, !joined {
                    joined = true
                    LoomLayerTransaction.joinRunLoopCommit()
                    LoomFrameCommit.releaseRetired()
                }
                guard traced else { return run() }
                let start = LoomHostClock.now
                run()
                spent.append("\(id)\(fast ? "f" : ""):\(String(format: "%.2f", (LoomHostClock.now - start) * 1000))")
            },
            afterTicks: { LoomFrameCommit.runDueWork() }
        )
        if traced, LoomHostClock.now - began > 0.005 {
            LoomGlideTrace.log("frame.work total=\(String(format: "%.2f", (LoomHostClock.now - began) * 1000))ms subscribers=\(spent.joined(separator: ","))")
        }
    }
}
