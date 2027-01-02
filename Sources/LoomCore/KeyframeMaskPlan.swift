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

    private static let order = ["maskWidth", "maskHeight", "maskRadius", "maskX", "maskY"]

    public let samples: [String: [Double]]
    public let inverted: Bool
    public let ring: Double
    public let bounds: CGRect
    public let position: CGPoint
    public let radius: Double
    public let tracks: [Track]
    public let reveal: [(time: Double, rect: CGRect)]
    private let rest: LoomKeyframeMask
    private let continuous: Bool
    private let circular: Bool

    public init?(_ k: LoomKeyframes, bounds layer: CGRect = .zero, ySign: Double = 1, limit: Double = .greatestFiniteMagnitude) {
        guard k.hasMask else { return nil }
        let flags = (k.maskInverted ? 1 : 0) | (k.maskContinuous ? 2 : 0) | (k.maskCircular ? 4 : 0)
        let trackArgs: [Value] = Self.order.map { name in
            guard let values = k.values[name], !values.isEmpty else { return .null }
            return .list([.list(values.map(Value.double)), k.trackCurves[name]?.value ?? .null])
        }
        let args: [Value] = [
            .string("maskPlan"),
            .double(Double(layer.origin.x)), .double(Double(layer.origin.y)),
            .double(Double(layer.size.width)), .double(Double(layer.size.height)),
            .double(ySign), .double(limit), .int(flags),
            .list((k.times ?? []).map(Value.double)),
            k.timing.value,
            .list((k.curves ?? []).map(\.value)),
            .list(trackArgs),
        ]
        guard var reader = LoomRustReader.frames(.list(args)),
              let ring = reader.double(),
              let bx = reader.double(), let by = reader.double(), let bw = reader.double(), let bh = reader.double(),
              let px = reader.double(), let py = reader.double(), let radius = reader.double(),
              let rx = reader.double(), let ry = reader.double(), let rw = reader.double(), let rh = reader.double(),
              let rr = reader.double(),
              let samples = reader.frameTracks({ $0.frameNumbers() }),
              let tracks: [Track] = reader.items({ r in
                  guard let name = r.text(), let path = r.text(), let add = r.byte(), let vals = r.frameNumbers() else { return nil }
                  return Track(name: name, path: path, values: vals, additive: add != 0)
              }),
              let reveal: [(time: Double, rect: CGRect)] = reader.items({ r in
                  guard let t = r.double(), let x = r.double(), let y = r.double(), let w = r.double(), let h = r.double() else { return nil }
                  return (t, CGRect(x: x, y: y, width: w, height: h))
              }) else { return nil }
        self.samples = samples
        self.inverted = k.maskInverted
        self.ring = ring
        self.bounds = CGRect(x: bx, y: by, width: bw, height: bh)
        self.position = CGPoint(x: px, y: py)
        self.radius = radius
        self.tracks = tracks
        self.reveal = reveal
        self.rest = LoomKeyframeMask(rect: CGRect(x: rx, y: ry, width: rw, height: rh), radius: rr, inverted: k.maskInverted)
        self.continuous = k.maskContinuous
        self.circular = k.maskCircular
    }

    public func isContinuous(on smooth: Bool) -> Bool { continuous || !circular && smooth }

    public func shown(smooth: Bool = false) -> LoomKeyframeMask {
        LoomKeyframeMask(rect: rest.rect, radius: rest.radius, inverted: inverted, isContinuous: isContinuous(on: smooth))
    }
}

extension LoomKeyframes {
    public var hasMask: Bool { values.keys.contains(where: Self.maskTracks.contains) }

    package static let farthest = 1e6
}
