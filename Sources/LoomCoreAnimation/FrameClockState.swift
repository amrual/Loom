import CLoomBridge

public struct LoomFrameRatePreference: Equatable, Sendable {
    public let minimum: Float, maximum: Float, preferred: Float

    public init(minimum: Float, maximum: Float, preferred: Float) { (self.minimum, self.maximum, self.preferred) = (minimum, maximum, preferred) }
    public static func steady(_ rate: Float) -> LoomFrameRatePreference { LoomFrameRatePreference(minimum: rate, maximum: rate, preferred: rate) }
    public static func fast(screenRate: Float, lowPower: Bool) -> LoomFrameRatePreference? { loom_clock_schedule(screenRate, screenRate, screenRate, true, 0, false, 1, true, [], 0, lowPower, false).choice.preference }
}

extension LoomRateChoice {
    package var preference: LoomFrameRatePreference? { valid ? LoomFrameRatePreference(minimum: minimum, maximum: maximum, preferred: preferred) : nil }
}

public final class LoomFrameClockRegistry {
    private final class Subscriber {
        let id: Int, interval: Double, fast: Bool, tick: (Double) -> Void
        var last: Double?, paused = 0.0
        init(_ id: Int, _ interval: Double, _ fast: Bool, _ last: Double?, _ tick: @escaping (Double) -> Void) { (self.id, self.interval, self.fast, self.last, self.tick) = (id, interval, fast, last, tick) }
        func wait(at now: Double) -> Double { if let last, interval > 0 { interval * 0.9 - (now - last) } else { 0 } }
        func notify(at now: Double) -> Double? {
            guard wait(at: now) <= 0 else { return nil }
            let dt = last.map { now - $0 - paused } ?? 0
            (last, paused) = (now, 0)
            return dt
        }
    }

    private var subscribers: [Subscriber] = [], nextId = 0
    public init() {}

    public static func interval(maxFps: Double, untrusted: Bool = false) -> Double {
        let clamped = maxFps.isFinite ? max(0, maxFps) : 0
        let fps = untrusted ? (clamped > 0 ? min(clamped, 30) : 30) : clamped
        return fps > 0 ? 1 / fps : 0
    }

    public var count: Int { subscribers.count }
    public var isEmpty: Bool { subscribers.isEmpty }
    public var wantsFast: Bool { subscribers.contains(where: \.fast) }
    package var shortestInterval: Double { subscribers.reduce(into: nil as Double?) { shortest, s in shortest = shortest.map { min($0, s.interval) } ?? s.interval } ?? 1 / 60 }

    public func nextTick(after now: Double) -> Double? {
        subscribers.reduce(into: nil as Double?) { earliest, s in
            let due = now + s.wait(at: now)
            if earliest.map({ due < $0 }) ?? true { earliest = due }
        }
    }

    public func add(maxFps: Double, fast: Bool = false, initialTimestamp: Double? = nil, untrusted: Bool = false, tick: @escaping (Double) -> Void) -> Int {
        defer { nextId += 1 }
        subscribers.append(Subscriber(nextId, Self.interval(maxFps: maxFps, untrusted: untrusted), fast, initialTimestamp, tick))
        return nextId
    }

    public func remove(_ id: Int) { if let index = subscribers.firstIndex(where: { $0.id == id }) { subscribers.remove(at: index) } }
    public func resetLastTimestamps(to timestamp: Double?) { for s in subscribers { (s.last, s.paused) = (timestamp, 0) } }
    public func pause(for seconds: Double) { for s in subscribers { s.paused += seconds } }

    public func deliver(at now: Double, onSubscriberTick: ((Int, Bool, () -> Void) -> Void)? = nil, afterTicks: (() -> Void)? = nil) {
        let snapshot = subscribers
        for s in snapshot {
            guard let dt = s.notify(at: now) else { continue }
            if let onSubscriberTick { onSubscriberTick(s.id, s.fast) { s.tick(dt) } } else { s.tick(dt) }
        }
        afterTicks?()
    }
}
