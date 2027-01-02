import Foundation
import LoomCore
import LoomCoreAnimation

enum LoomFrameCommit {
    static var transaction = LoomAnimationTransaction()
    private static var batches = 0, depth = 0
    private static var drainScheduled = false
    private static var deliveries: [() -> Void] = [], hostWork: [() -> Void] = []
    private typealias Timed = (due: Double, needed: () -> Bool, work: () -> Void)
    private static var timed: [Timed] = []
    private static var nextDue = Double.infinity
    private static var retired = LoomRetirement<AnyObject>()
    static var shaderContentsChanged: (() -> Void)?

    static var defers: Bool { batches > 0 }
    static var hasPending: Bool { !hostWork.isEmpty || !deliveries.isEmpty }
    static var queuesHostWork: Bool { Thread.isMainThread && (!hostWork.isEmpty || (defers && depth == 0)) }

    static func waitsForFrame() -> Bool { defers || (depth == 0 && Thread.isMainThread && LoomFrameClock.requestFrame()) }

    static func drainInFrame() {
        if hasPending || !timed.isEmpty { frame(bracket: true) {} }
    }

    static func beginFrames() { batches += 1 }

    static func endFrames() {
        batches -= 1
        guard !defers else { return }
        let pending = hasPending, scheduleDrain = pending && !drainScheduled
        if scheduleDrain { drainScheduled = true }
        let due = timed, first = nextDue
        timed = []
        nextDue = .infinity
        let held = retired.takeAll()
        if !held.isEmpty { DispatchQueue.main.async { withExtendedLifetime(held) {} } }
        if pending || first <= LoomHostClock.now, LoomFrameClock.requestFrame() {
            if !due.isEmpty {
                timed.insert(contentsOf: due, at: 0)
                nextDue = min(first, nextDue)
            }
        } else {
            for item in due { after(max(0, item.due - LoomHostClock.now), if: item.needed, item.work) }
        }
        guard scheduleDrain else { return }
        DispatchQueue.main.async {
            drainScheduled = false
            guard !defers && hasPending else { return }
            LoomLayerTransaction.begin()
            drain()
            LoomLayerTransaction.commit()
        }
    }

    static func deliver(_ action: @escaping () -> Void) {
        if defers || !deliveries.isEmpty || (waitsForFrame() && (defers || !deliveries.isEmpty)) {
            deliveries.append(action)
            return
        }
        LoomLayerTransaction.begin(animated: false)
        action()
        LoomLayerTransaction.commit()
    }

    static func perform(_ action: @escaping () -> Void) {
        if queuesHostWork { hostWork.append(action) } else { action() }
    }

    static func retire(_ layer: AnyObject) {
        guard defers else { return }
        retired.retire(layer)
    }

    static func releaseRetired() {
        let now = LoomHostClock.now
        let outlived = transaction.targetTime.map { retired.turn(to: $0, now: now) } ?? retired.turnIfStalled(now: now)
        withExtendedLifetime(outlived) {}
    }

    static func afterAnimations(on layer: LoomAnimatedLayer, keys: [String], again: Bool = false, _ work: @escaping () -> Void) {
        let tracks = layer.timingTracks(for: keys), now = LoomHostClock.now
        let end = LoomAnimationTimingTrack.end(of: tracks, now: now) ?? now + (tracks.map(\.duration).max() ?? 0)
        after(end - now, if: { [weak layer] in layer != nil }) { [weak layer] in
            if let layer, timeLeft(on: layer, keys: keys, again: again) != nil { return afterAnimations(on: layer, keys: keys, again: true, work) }
            work()
            shaderContentsChanged?()
        }
    }

    static func timeLeft(on layer: LoomAnimatedLayer, keys: [String], again: Bool = false) -> Double? {
        let tracks = layer.timingTracks(for: keys).filter { !again || $0.startTime != nil }, now = LoomHostClock.now
        guard let end = LoomAnimationTimingTrack.end(of: tracks, now: now), end > now else { return nil }
        return end - now
    }

    static func after(_ delay: Double, if needed: @escaping () -> Bool = { true }, _ work: @escaping () -> Void) {
        if defers {
            let due = LoomHostClock.now + delay
            let i = timed.lastIndex { !($0.due > due) }.map { $0 + 1 } ?? 0
            timed.insert((due, needed, work), at: i)
            nextDue = min(nextDue, due)
            return
        }
        let timer = DispatchSource.makeTimerSource(queue: .main)
        timer.schedule(deadline: .now() + delay, leeway: .milliseconds(1))
        timer.setEventHandler {
            timer.cancel()
            if needed(), !inNextFrame(work) { work() }
        }
        timer.resume()
    }

    static func inNextFrame(_ work: @escaping () -> Void) -> Bool {
        guard waitsForFrame(), defers else { return false }
        after(0, work)
        return true
    }

    static func runDueWork() {
        guard nextDue != .infinity else { return }
        let now = LoomHostClock.now
        guard nextDue <= now else { return }
        nextDue = .infinity
        if timed.count == 1 {
            let item = timed.removeLast()
            if item.needed() { item.work() }
            return
        }
        var due: [Timed] = []
        due.reserveCapacity(timed.count)
        timed.removeAll {
            if $0.due <= now { due.append($0); return true }
            nextDue = min(nextDue, $0.due)
            return false
        }
        for item in due where item.needed() { item.work() }
    }

    static func frame(bracket: Bool = false, _ step: () -> Void) {
        let topLevel = depth == 0, pending = hasPending
        depth += 1
        defer { depth -= 1 }
        guard topLevel else { return step() }
        LoomLayerTransaction.joinRunLoopCommit()
        releaseRetired()
        guard bracket || pending else { return step() }
        LoomLayerTransaction.begin()
        drain()
        step()
        LoomLayerTransaction.commit()
    }

    private static func drain() {
        runDueWork()
        let host = hostWork
        hostWork = []
        for work in host { work() }
        guard !deliveries.isEmpty else { return }
        let batch = deliveries
        deliveries = []
        LoomLayerTransaction.begin(animated: false)
        for action in batch { action() }
        LoomLayerTransaction.commit()
    }
}
