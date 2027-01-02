import CLoomBridge
import Foundation

public struct LoomAnimationTiming: Hashable {
    public enum Kind: Hashable {
        case timing(String)
        case spring(mass: Double, stiffness: Double, damping: Double, springDuration: Double = 0)
        case bezier(Double, Double, Double, Double)
    }

    public var kind: Kind
    public var duration: Double
    public var delay: Double
    private(set) var hasFiniteParameters = true

    public init(kind: Kind, duration: Double, delay: Double) {
        (self.kind, self.duration, self.delay) = (kind, duration, delay)
    }

    public static func spring(response: Double, bounce: Double, delay: Double = 0) -> LoomAnimationTiming {
        let natural = 2 * .pi / min(3600, max(0.05, response)), stiffness = natural * natural
        let damping = 2 * (1 - min(0.95, max(-1, bounce))) * stiffness.squareRoot()
        var timing = LoomAnimationTiming(kind: .spring(mass: 1, stiffness: stiffness, damping: damping),
                                         duration: settling(mass: 1, stiffness: stiffness, damping: damping), delay: max(0, delay))
        timing.hasFiniteParameters = response.isFinite && bounce.isFinite && delay.isFinite
        return timing
    }

    public static func settling(mass: Double, stiffness: Double, damping: Double) -> Double {
        let omega = (stiffness / mass).squareRoot(), zeta = damping / (2 * (stiffness * mass).squareRoot())
        let decay = zeta < 1 ? zeta * omega : omega / (zeta + max(0, zeta * zeta - 1).squareRoot())
        return decay > 0 ? min(4, max(0.1, log(1000) / decay)) : 2
    }

    public static func settlingDuration(mass: Double, stiffness: Double, damping: Double) -> Double {
        let m = mass <= 0 ? 1 : mass, k = stiffness <= 0 ? 100 : stiffness, d = damping < 0 ? 10 : damping
        let natural = (k / m).squareRoot(), ratio = d / (2 * (k * m).squareRoot())
        guard ratio > 0 else { return Double(Float.greatestFiniteMagnitude) }
        return ratio < 1 ? log((1 + ratio / (1 - ratio * ratio).squareRoot()) / 0.001) / (ratio * natural)
            : ceil(9.233413476451 / (natural * 0.1)) * 0.1
    }

    package static let presetPoints: [(Double, Double, Double, Double)] = [(0, 0, 1, 1), (0.42, 0, 1, 1), (0, 0, 0.58, 1), (0.42, 0, 0.58, 1), (0.25, 0.1, 0.25, 1)]

    package static func springRemaining(omega: Double, damping: Double, velocity: Double = 0, at time: Double) -> Double {
        if !(damping < 1) { return exp(-omega * time) * (1 + (omega - velocity) * time) }
        let turn = omega * (1 - damping * damping).squareRoot()
        return exp(-damping * omega * time) * (cos(turn * time) + (damping * omega - velocity) / turn * sin(turn * time))
    }

    public func progress(at elapsed: Double) -> Double {
        let t = elapsed - delay
        guard t > 0 else { return 0 }
        guard duration > 0, t < duration else { return 1 }
        switch kind {
        case let .timing(name):
            let i = Int(Self.presetIndex(name)), p = Self.presetPoints[i]
            return i == 0 ? t / duration : loom_clock_bezier(p.0, p.1, p.2, p.3, t / duration)
        case let .bezier(a, b, c, d):
            return loom_clock_bezier(a, b, c, d, t / duration)
        case let .spring(mass, stiffness, damping, span):
            let m = max(0.001, mass), omega = (max(0, stiffness) / m).squareRoot()
            let zeta = damping / (2 * max(0.0001, stiffness * m).squareRoot())
            return 1 - Self.springRemaining(omega: omega, damping: zeta, at: span > 0 ? t / duration * span : t)
        }
    }

    package static func presetIndex(_ name: String) -> UInt8 {
        ["linear", "easeIn", "easeOut", "easeInOut"].firstIndex(of: name).map(UInt8.init) ?? 4
    }

    public static func bezier(_ x1: Double, _ y1: Double, _ x2: Double, _ y2: Double, _ x: Double) -> Double {
        loom_clock_bezier(x1, y1, x2, y2, x)
    }
}
