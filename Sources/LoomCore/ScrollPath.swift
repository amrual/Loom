import CLoomBridge
import Foundation
import LoomGeometry

public struct LoomScrollPath: Equatable {
    public struct Change: Equatable {
        public let move: CGPoint, scale: CGFloat, opacity: CGFloat?

        public func carrying(_ pose: CGAffineTransform, about corner: CGPoint) -> CGAffineTransform {
            CGAffineTransform(a: scale, b: 0, c: 0, d: scale, tx: corner.x * (1 - scale), ty: corner.y * (1 - scale))
                .concatenating(pose).concatenating(CGAffineTransform(translationX: move.x, y: move.y))
        }
    }

    public struct Track: Equatable { public let times: [TimeInterval], moves: [CGPoint], scales: [CGFloat]?, opacities: [CGFloat]? }

    public let offset: CGFloat, isMirrored: Bool, fades: Bool
    private let samples: [Double]

    public init?(_ element: Element) { self.init(element.style.scrollPath, mirrored: element.mirroredInParent) }

    public init?(_ value: Value, mirrored: Bool = false) {
        guard case let .record(fields) = value, let offset = fields["offset"]?.asFiniteDouble,
              let stops = fields["at"]?.asList, !stops.isEmpty else { return nil }
        var samples = [Double](repeating: 0, count: stops.count * 5)
        for (index, stop) in stops.enumerated() {
            guard let at = stop.asFiniteDouble, index == 0 || at > samples[index * 5 - 5] else { return nil }
            samples[index * 5] = at
            samples[index * 5 + 3] = 1
            samples[index * 5 + 4] = 1
        }
        var fades = false
        for (channel, name) in ["x", "y", "scale", "opacity"].enumerated() {
            guard let value = fields[name], value != .null else { continue }
            guard let list = value.asList, list.count == stops.count else { return nil }
            for (index, item) in list.enumerated() {
                guard let number = item.asFiniteDouble else { return nil }
                samples[index * 5 + channel + 1] = mirrored && channel == 0 ? -number : number
                if channel == 3 && number != samples[4] { fades = true }
            }
        }
        (self.offset, self.samples, isMirrored, self.fades) = (CGFloat(offset), samples, mirrored, fades)
    }

    public func corner(of size: CGSize) -> CGPoint { CGPoint(x: isMirrored ? size.width : 0, y: 0) }

    public func track(times: [TimeInterval], offsets: [CGFloat], origin: CGFloat) -> Track? {
        ride(times, offsets, from: origin, crossings: max(0, times.count - 1) * (samples.count / 5))
    }

    public func rest(at offset: CGFloat) -> Track? {
        return ride([0, 1], [offset, offset])
    }

    public func change(at offset: CGFloat) -> Change? {
        rest(at: offset).map { Change(move: $0.moves[0], scale: $0.scales?[0] ?? 1, opacity: $0.opacities?[0]) }
    }

    private func ride(_ times: [Double], _ offsets: [CGFloat], from origin: CGFloat = 0, crossings: Int = 0) -> Track? {
        guard times.count == offsets.count else { return nil }
        var frames = [LoomPathFrame](repeating: .init(), count: times.count + crossings)
        let run = loom_path_run(samples, samples.count, offset, times, offsets.map { Double($0) }, times.count, origin, &frames, frames.count)
        guard run.count > 0 else { return nil }
        let kept = frames.prefix(run.count)
        return Track(times: kept.map(\.time), moves: kept.map { CGPoint(x: $0.x, y: $0.y) },
                     scales: run.scales ? kept.map { CGFloat($0.scale) } : nil, opacities: run.fades ? kept.map { CGFloat($0.opacity) } : nil)
    }
}
