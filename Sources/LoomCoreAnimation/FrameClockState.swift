import CLoomBridge
import Foundation

public struct LoomFrameRatePreference: Equatable, Sendable {
    public let minimum: Float
    public let maximum: Float
    public let preferred: Float

    public init(minimum: Float, maximum: Float, preferred: Float) {
        self.minimum = minimum
        self.maximum = maximum
        self.preferred = preferred
    }

    public static func steady(_ rate: Float) -> LoomFrameRatePreference {
        LoomFrameRatePreference(minimum: rate, maximum: rate, preferred: rate)
    }

    public static func fast(screenRate: Float, lowPower: Bool) -> LoomFrameRatePreference? {
        resolve(wantsFast: true, pacedRate: nil, maxRate: 0, screenRate: screenRate, lowPower: lowPower)
    }

    public static func resolve(wantsFast: Bool, pacedRate: Float?, maxRate: Float, screenRate: Float, lowPower: Bool) -> LoomFrameRatePreference? {
        loom_clock_rate(wantsFast, pacedRate != nil, pacedRate ?? 0, maxRate, screenRate, lowPower).preference
    }
}

extension LoomRateChoice {
    package var preference: LoomFrameRatePreference? {
        valid ? LoomFrameRatePreference(minimum: minimum, maximum: maximum, preferred: preferred) : nil
    }
}

public enum LoomFrameClockPolicy {
    public static let minFramePeriod: Double = 1.0 / 480
    public static let maxFramePeriod: Double = 0.1

    public static func clampedFramePeriod(_ delta: Double) -> Double {
        loom_clock_clamp_period(delta)
    }

    public static func clampedRequestedFps(_ maxFps: Double, untrusted: Bool) -> Double {
        loom_clock_requested_fps(maxFps, untrusted)
    }
}

public final class LoomFrameClockRegistry {
    private final class Subscriber {
        var state: LoomClockSubscriber
        let tick: (Double) -> Void

        init(_ state: LoomClockSubscriber, _ tick: @escaping (Double) -> Void) {
            self.state = state
            self.tick = tick
        }
    }

    private var subscribers: [Subscriber] = []
    private var nextId = 0

    public init() {}

    public var count: Int { subscribers.count }
    public var isEmpty: Bool { subscribers.isEmpty }

    package var intervals: [Double] { subscribers.map { $0.state.interval } }
    public var wantsFast: Bool { subscribers.contains { $0.state.fast } }

    public func nextTick(after now: Double) -> Double? {
        subscribers.lazy.map { loom_clock_next($0.state, now) }.min()
    }

    public func add(maxFps: Double, fast: Bool = false, initialTimestamp: Double? = nil, tick: @escaping (Double) -> Void) -> Int {
        let id = nextId
        nextId += 1
        let state = loom_clock_subscriber(id, maxFps, fast, initialTimestamp != nil, initialTimestamp ?? 0)
        subscribers.append(Subscriber(state, tick))
        return id
    }

    public func remove(_ id: Int) {
        if let index = subscribers.firstIndex(where: { $0.state.id == id }) { subscribers.remove(at: index) }
    }

    public func resetLastTimestamps(to timestamp: Double?) {
        for subscriber in subscribers {
            subscriber.state = loom_clock_reset(subscriber.state, timestamp != nil, timestamp ?? 0)
        }
    }

    public func pause(for seconds: Double) {
        for subscriber in subscribers { subscriber.state = loom_clock_pause(subscriber.state, seconds) }
    }

    public func deliver(at now: Double, ordered: Bool, bracket: ((Bool, () -> Void) -> Void)? = nil, onSubscriberTick: ((Int, Bool, () -> Void) -> Void)? = nil, afterTicks: (() -> Void)? = nil) {
        let snapshot = subscribers
        let body = {
            for subscriber in snapshot {
                let step = loom_clock_notify(&subscriber.state, now)
                guard step.due else { continue }
                if let onSubscriberTick {
                    onSubscriberTick(subscriber.state.id, subscriber.state.fast) { subscriber.tick(step.dt) }
                } else {
                    subscriber.tick(step.dt)
                }
            }
            afterTicks?()
        }
        if let bracket {
            bracket(snapshot.count > 1, body)
        } else {
            body()
        }
    }
}
