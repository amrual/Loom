import Foundation

public struct LoomKeyframeMask: Equatable {
    public static let layerName = "loom.mirror.mask"
    public let rect: CGRect
    public let radius: Double
    public let inverted: Bool
    public let isContinuous: Bool

    public init(rect: CGRect, radius: Double = 0, inverted: Bool = false, isContinuous: Bool = false) {
        self.rect = rect
        self.radius = max(0, min(radius, Double(rect.width) / 2, Double(rect.height) / 2))
        self.inverted = inverted
        self.isContinuous = isContinuous
    }
}

public struct LoomKeyframeMaskPlan {
    public struct Track: Equatable {
        public let name: String
        public let path: String
        public let values: [Double]
        public let additive: Bool
    }

    public let samples: [String: LoomKeyframeTrack]
    private let frames: LoomKeyframes
    private let layer: CGRect
    private let limit: Double

    public init?(_ k: LoomKeyframes, bounds layer: CGRect = .zero, ySign: Double = 1, limit: Double = .greatestFiniteMagnitude) {
        guard k.hasMask else { return nil }
        var samples: [String: LoomKeyframeTrack] = [:]
        for name in LoomKeyframes.maskTracks {
            guard let values = k.values[name], !values.isEmpty else { continue }
            let shifts = name == "maskX" || name == "maskY", sign = name == "maskY" ? ySign : 1
            samples[name] = LoomKeyframeTrack(values.map { shifts ? LoomKeyframes.bounded($0, by: limit) * sign : max(0, LoomKeyframes.bounded($0, by: limit)) }, in: k, named: name)
        }
        (self.samples, frames, self.layer, self.limit) = (samples, k, layer, limit)
    }

    public var inverted: Bool { frames.maskInverted }

    public var ring: Double {
        let whole = LoomKeyframes.bounded(layer.size, by: limit), shifts = ["maskX", "maskY"].flatMap { samples[$0]?.values ?? [] }
        return inverted ? whole.width + whole.height + 2 * (shifts.map(abs).max() ?? 0) : 0
    }

    public var bounds: CGRect {
        let size = shown().rect.size, ring = CGFloat(ring)
        return CGRect(x: 0, y: 0, width: size.width + 2 * ring, height: size.height + 2 * ring)
    }

    public var position: CGPoint {
        let rect = shown().rect
        return CGPoint(x: rect.midX, y: rect.midY)
    }

    public var radius: Double { (samples["maskRadius"]?.values.last ?? 0) + ring }

    public var tracks: [Track] {
        func track(_ name: String, _ path: String, additive: Bool = false, _ value: (_ sample: Double, _ last: Double) -> Double) -> Track? {
            samples[name].map { sampled in
                Track(name: name, path: path, values: sampled.values.map { value($0, sampled.values.last ?? 0) }, additive: additive)
            }
        }
        let ring = ring
        return [
            track("maskWidth", "bounds.size.width") { sample, _ in sample + 2 * ring },
            track("maskHeight", "bounds.size.height") { sample, _ in sample + 2 * ring },
            track("maskRadius", "cornerRadius") { sample, _ in sample + ring },
            track("maskX", "position.x", additive: true) { $0 - $1 },
            track("maskY", "position.y", additive: true) { $0 - $1 },
        ].compactMap { $0 }
    }

    public func isContinuous(on smooth: Bool) -> Bool { frames.maskContinuous || !frames.maskCircular && smooth }

    public func shown(at progress: Double = .infinity, in frame: CGRect? = nil, smooth: Bool = false) -> LoomKeyframeMask {
        func value(_ name: String) -> Double? { samples[name].map { LoomKeyframes.bounded($0.value(at: progress), by: limit) } }
        let bounds = frame ?? layer, whole = LoomKeyframes.bounded(bounds.size, by: limit)
        let width = max(0, value("maskWidth") ?? whole.width), height = max(0, value("maskHeight") ?? whole.height)
        let x = Double(bounds.minX) + (whole.width - width) / 2 + (value("maskX") ?? 0)
        let y = Double(bounds.minY) + (whole.height - height) / 2 + (value("maskY") ?? 0)
        return LoomKeyframeMask(rect: CGRect(x: x, y: y, width: width, height: height), radius: value("maskRadius") ?? 0, inverted: inverted, isContinuous: isContinuous(on: smooth))
    }
}

extension LoomKeyframes {
    public var hasMask: Bool { values.keys.contains(where: Self.maskTracks.contains) }

    package static let farthest = 1e6

    package static func bounded(_ value: Double, by limit: Double = farthest, else rest: Double = 0) -> Double { value.isFinite ? min(limit, max(-limit, value)) : rest }

    fileprivate static func bounded(_ size: CGSize, by limit: Double) -> (width: Double, height: Double) { (bounded(Double(size.width), by: limit), bounded(Double(size.height), by: limit)) }
}
