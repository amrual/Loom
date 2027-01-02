import Foundation

public struct LoomKeyframeSegments: Equatable {
    public let keys: [Double]
    private let curves: [LoomTimingCurve]
    private let ordered: Bool

    public init(count: Int, in k: LoomKeyframes, named name: String? = nil) {
        let supplied = k.times(for: count), last = Double(max(1, count - 1))
        keys = supplied ?? (0..<max(0, count)).map { Double($0) / last }
        ordered = supplied.map { zip($0, $0.dropFirst()).allSatisfy(<=) } ?? true
        curves = k.timings(for: name).map(LoomTimingCurve.init)
    }

    public func sample(at progress: Double) -> (from: Int, to: Int, fraction: Double)? {
        guard let first = keys.first, let last = keys.last else { return nil }
        let end = keys.count - 1
        if !(progress >= first) { return (0, 0, 0) }
        if !(progress < last) { return (end, end, 0) }
        var low = 1, high = end
        if ordered && end > 17 {
            while low < high { let mid = low + (high - low) / 2; if progress >= keys[mid] { low = mid + 1 } else { high = mid } }
        } else { low = (1..<end).first { !(progress >= keys[$0]) } ?? end }
        let index = low - 1, start = keys[index], stop = keys[low]
        let raw = stop > start ? (progress - start) / (stop - start) : 1
        return (index, low, curves.isEmpty ? raw : curves[min(index, curves.count - 1)].value(at: raw))
    }
}

public struct LoomKeyframeTrack {
    public var keys: [Double] { segments.keys }
    public let values: [Double]
    private let segments: LoomKeyframeSegments

    public init(_ values: [Double], in k: LoomKeyframes, named name: String? = nil) {
        (self.values, segments) = (values, LoomKeyframeSegments(count: values.count, in: k, named: name))
    }

    public func value(at progress: Double) -> Double {
        guard let part = segments.sample(at: progress), part.to < values.count else { return values.last ?? 0 }
        let start = values[part.from]
        return part.from == part.to ? start : start + (values[part.to] - start) * part.fraction
    }
}

extension LoomKeyframes {
    public func times(for count: Int) -> [Double]? { times?.count == count ? times : nil }

    package func timings(for track: String?) -> [LoomTiming] {
        if let own = track.flatMap({ trackCurves[$0] }) { return [own] }
        return curves.flatMap { $0.isEmpty ? nil : $0 } ?? [timing]
    }
}

public struct LoomKeyframeClock {
    private let start: Double, offset: Double, cycle: Double, total: Double
    public let duration: Double

    public init(_ k: LoomKeyframes, start: Double) {
        let duration = max(0.001, k.duration), cycle = duration * (k.autoreverse ? 2 : 1)
        let repeats: Float = k.repeatCount >= 1 ? k.repeatCount : 1
        (self.start, self.duration, offset, self.cycle, total) = (start, duration, k.offset, cycle, repeats == .infinity ? .infinity : cycle * Double(repeats))
    }

    package func sample(at now: Double) -> (progress: Double?, elapsed: Double) { (progress(at: now), now - start + offset) }

    public func progress(at now: Double) -> Double? {
        let elapsed = now - start + offset
        guard elapsed < total else { return nil }
        guard elapsed > 0 else { return 0 }
        let phase = (cycle == 1 ? elapsed - elapsed.rounded(.towardZero) : elapsed < cycle ? elapsed : elapsed.truncatingRemainder(dividingBy: cycle)) / duration
        return phase > 1 ? 2 - phase : phase
    }
}
