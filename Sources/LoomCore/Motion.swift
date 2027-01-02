import CLoomBridge
import LoomBridge
import Foundation
import LoomCoreAnimation

public enum LoomTiming: Hashable, Sendable {
    static let names = ["", "linear", "easeIn", "easeOut", "easeInOut", "default"]
    case named(String)
    case bezier(Double, Double, Double, Double)

    public static func parse(_ v: Value?) -> LoomTiming? {
        switch v {
        case let .string(name)?: return LoomParsedCurve.parse(.string(name)).timing
        case let .list(values)? where values.count == 4: return LoomParsedCurve.parse(.list(values)).timing
        default: return nil
        }
    }
}

extension LoomParsedCurve {
    static func parse(_ v: Value) -> LoomParsedCurve {
        let input = LoomRustPacket(v).bytes
        return loom_curve_value(input, input.count)
    }

    var timing: LoomTiming? {
        switch kind {
        case 1...5: return .named(LoomTiming.names[Int(kind)])
        case 6: return .bezier(a, b, c, d)
        default: return nil
        }
    }

    var curve: LoomCurve? {
        if kind == 7 {
            return LoomCurve(kind: .spring(mass: a, stiffness: b, damping: c, springDuration: d), duration: duration, delay: delay)
        }
        return timing.map { .timed($0, duration: duration, delay: delay) }
    }
}

public typealias LoomCurve = LoomAnimationTiming

extension LoomCurve {
    public static func timed(_ timing: LoomTiming, duration: Double, delay: Double) -> LoomCurve {
        switch timing {
        case let .named(n): return LoomCurve(kind: .timing(n), duration: duration, delay: delay)
        case let .bezier(a, b, c, d): return LoomCurve(kind: .bezier(a, b, c, d), duration: duration, delay: delay)
        }
    }

    public static func parse(_ v: Value) -> (Double, LoomCurve?) {
        let parsed = LoomParsedCurve.parse(v)
        return (parsed.duration, parsed.curve)
    }
}

public struct LoomKeyframeEvent: Hashable {
    public var at: Double
    public var name: String
    public var arguments: [Value] = []
}

public struct LoomKeyframeTimeline: Hashable {
    public var since: Double
    public var from: Double
    public var to: Double
    public var duration: Double
    public var curve: LoomTiming
}

public struct LoomKeyframeCopies: Hashable {
    public var count: Int
    public var spacing: [Double]
    public var counts: [Double]
    public var alpha: [Double]
    public var weights: [[Double]]
    public var color: Value
}

extension LoomRustReader {
    mutating func frameCurve(timed: Bool = false) -> LoomParsedCurve? {
        guard let kind = integer(timed ? 1 : 4) else { return nil }
        var curve = LoomParsedCurve()
        curve.kind = UInt32(kind)
        if timed {
            guard let duration = double(), let delay = double() else { return nil }
            curve.duration = duration
            curve.delay = delay
        }
        if kind >= 6 {
            guard let a = double(), let b = double(), let c = double(), let d = double() else { return nil }
            (curve.a, curve.b, curve.c, curve.d) = (a, b, c, d)
        }
        return curve
    }
}

private extension LoomRustReader {
    static func frames(_ value: Value) -> Self? {
        let bytes = LoomRustPacket.compactRecord(value)
        var buffer = [UInt8](repeating: 0, count: 512)
        let reply = loom_host_keyframes(bytes, bytes.count, &buffer, buffer.count, nil, nil, nil, nil, nil, nil, nil, nil, nil, nil, nil)
        guard reply.state == LOOM_BRIDGE_DONE else { return nil }
        if reply.id == 0 { return Self(buffer, count: reply.length) }
        return (try? reply.bytes()).map { Self($0) }
    }

    mutating func frameTracks<T>(_ read: (inout Self) -> T?) -> [String: T]? {
        guard let count = count() else { return nil }
        var result = Dictionary<String, T>(minimumCapacity: min(32, count))
        for _ in 0..<count {
            guard let name = text(), let track = read(&self) else { return nil }
            result[name] = track
        }
        return result
    }

    mutating func frameNumbers() -> [Double]? { items(minimum: 8) { $0.double() } }

    mutating func copies() -> LoomKeyframeCopies? {
        guard let count = count(), let spacing = frameNumbers(), let counts = frameNumbers(), let alpha = frameNumbers(),
              let weights = items({ $0.frameNumbers() }), let color = value() else { return nil }
        return LoomKeyframeCopies(count: count, spacing: spacing, counts: counts, alpha: alpha, weights: weights, color: color)
    }
}

public struct LoomKeyframes: Hashable {
    public static let maskTracks: Set<String> = ["maskWidth", "maskHeight", "maskRadius", "maskX", "maskY"]
    public static let shapeTracks: Set<String> = ["strokeStart", "strokeEnd", "lineDashPhase", "lineWidth"]
    public static let maxFrames = 512

    public var values: [String: [Double]]
    public var colors: [String: [Value]] = [:]
    public var lists: [String: [Value]] = [:]
    public var params: [String: [Double]] = [:]
    public var events: [LoomKeyframeEvent] = []
    public var restart: Value = .null
    public var since: Double?
    public var globalPhase = false
    public var offset: Double = 0
    public var settle: Double = 0
    public var times: [Double]?
    public var duration: Double
    public var repeatCount: Float
    public var autoreverse: Bool
    public var delay: Double
    public var timing: LoomTiming
    public var curves: [LoomTiming]?
    public var trackCurves: [String: LoomTiming] = [:]
    public var maskContinuous = false
    public var sampled = false
    public var timeline: LoomKeyframeTimeline?
    public var copies: LoomKeyframeCopies?
    public var maskCircular = false
    public var maskInverted = false

    var onlyMovesLayer: Bool {
        colors.isEmpty && lists.isEmpty && params.isEmpty && events.isEmpty && copies == nil && values.keys.allSatisfy { ["opacity", "scale", "scaleX", "scaleY", "rotation", "x", "y"].contains($0) }
    }

    public var trackCount: Int { values.count + colors.count + lists.count + params.count }

    private static let memoLock = NSLock()
    private static var memo: (Value, LoomKeyframes?)?

    public static func parse(_ v: Value) -> LoomKeyframes? {
        guard case .record = v else { return nil }
        if let hit = memoLock.withLock({ memo?.0 == v ? memo : nil }) { return hit.1 }
        let parsed = parseRecord(v)
        memoLock.withLock { memo = (v, parsed) }
        return parsed
    }

    private static func parseRecord(_ v: Value) -> LoomKeyframes? {
        guard var reader = LoomRustReader.frames(v), let hasCopies = reader.byte() else { return nil }
        if hasCopies == 2 {
            guard let duration = reader.double(), let delay = reader.double(), let reverse = reader.byte(),
                  let curve = reader.frameCurve()?.timing, let times = reader.frameNumbers(),
                  let values = reader.frameTracks({ $0.frameNumbers() }), reader.isAtEnd else { return nil }
            return LoomKeyframes(values: values, times: times.isEmpty ? nil : times, duration: duration, autoreverse: reverse != 0, delay: delay, timing: curve)
        }
        let copies = hasCopies == 0 ? nil : reader.copies()
        guard let values = reader.frameTracks({ $0.frameNumbers() }), let params = reader.frameTracks({ $0.frameNumbers() }),
              let colors = reader.frameTracks({ $0.values() }), var lists = reader.frameTracks({ $0.values() }),
              let texts = reader.items({ $0.text().map(Value.string) }),
              let events: [LoomKeyframeEvent] = reader.items({ r in
                  guard let at = r.double(), let name = r.text(), let args = r.values() else { return nil }
                  return LoomKeyframeEvent(at: at, name: name, arguments: args)
              }), let restart = reader.value(), let hasTimeline = reader.byte() else { return nil }
        if !texts.isEmpty { lists["text"] = texts }
        var timeline: LoomKeyframeTimeline?
        if hasTimeline != 0 {
            guard let since = reader.double(), let from = reader.double(), let to = reader.double(),
                  let duration = reader.double(), let curve = reader.frameCurve()?.timing else { return nil }
            timeline = LoomKeyframeTimeline(since: since, from: from, to: to, duration: duration, curve: curve)
        }
        guard let duration = reader.double(), let repeats = reader.double(), let delay = reader.double(),
              let since = reader.double(), let offset = reader.double(), let settle = reader.double(),
              let reverse = reader.byte(), let global = reader.byte(), let continuous = reader.byte(),
              let circular = reader.byte(), let inverted = reader.byte(), let sampled = reader.byte(), let timed = reader.byte() else { return nil }
        let times = timed == 0 ? nil : reader.frameNumbers()
        guard let curve = reader.frameCurve()?.timing, let curves = reader.items({ $0.frameCurve()?.timing }),
              let tracks = reader.frameTracks({ $0.frameCurve()?.timing }), reader.isAtEnd else { return nil }
        var k = LoomKeyframes(values: values, times: times, duration: duration, repeatCount: Float(repeats), autoreverse: reverse != 0,
                              delay: delay, timing: curve, curves: curves.isEmpty ? nil : curves)
        (k.colors, k.lists, k.params, k.events, k.restart) = (colors, lists, params, events, restart)
        (k.trackCurves, k.timeline, k.copies) = (tracks, timeline, copies)
        (k.since, k.globalPhase, k.offset, k.settle) = (since == 0 ? nil : since, global != 0, offset, settle)
        (k.maskContinuous, k.maskCircular, k.maskInverted, k.sampled) = (continuous != 0, circular != 0, inverted != 0, sampled != 0)
        return k
    }

    public init(values: [String: [Double]], times: [Double]? = nil, duration: Double, repeatCount: Float = 0, autoreverse: Bool = false, delay: Double = 0, timing: LoomTiming = .named("linear"), curves: [LoomTiming]? = nil) {
        self.values = values
        self.times = times
        self.duration = duration
        self.repeatCount = repeatCount
        self.autoreverse = autoreverse
        self.delay = delay
        self.timing = timing
        self.curves = curves
    }
}

public struct LoomTimingCurve: Equatable {
    @usableFromInline let x1: Double, y1: Double, x2: Double, y2: Double

    public init(_ timing: LoomTiming) {
        switch timing {
        case let .bezier(a, b, c, d): (x1, y1, x2, y2) = (a, b, c, d)
        case let .named(name):
            (x1, y1, x2, y2) = LoomAnimationTiming.presetPoints[max(0, (LoomTiming.names.firstIndex(of: name) ?? 1) - 1)]
        }
    }

    @inlinable public func value(at progress: Double) -> Double { x1 == y1 && x2 == y2 ? (progress > 0 ? min(1, progress) : 0) : LoomAnimationTiming.bezier(x1, y1, x2, y2, progress) }
}

public struct LoomSpringCurve: Hashable {
    public let omega: Double, damping: Double

    public init(omega: Double, damping: Double) {
        (self.omega, self.damping) = (omega.isFinite ? max(0, omega) : 0, damping.isFinite ? max(0, damping) : 1)
    }

    public init(mass: Double, stiffness: Double, damping: Double, settlingIn duration: Double) {
        let ratio = damping / (2 * (mass * stiffness).squareRoot())
        let settling = log(1000 * (1 + ratio / (1 - ratio * ratio).squareRoot())) * 2 * mass / damping
        self.init(omega: (stiffness / mass).squareRoot() * settling / duration, damping: ratio)
    }

    public func remaining(at time: Double) -> Double {
        !time.isFinite ? 0 : omega > 0 ? LoomAnimationTiming.springRemaining(omega: omega, damping: damping, at: time) : 1
    }
}
