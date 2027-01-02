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

    public func change(at offset: CGFloat) -> Change? {
        let position = Double(offset)
        var frames = [LoomPathFrame](repeating: .init(), count: 2)
        let run = loom_path_run(samples, samples.count, self.offset, [0, 1], [position, position], 2, 0, &frames, 2)
        guard run.count > 0 else { return nil }
        let frame = frames[0]
        return Change(move: CGPoint(x: frame.x, y: frame.y), scale: CGFloat(frame.scale), opacity: run.fades ? CGFloat(frame.opacity) : nil)
    }
}
