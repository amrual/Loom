import Foundation
import LoomGeometry

public struct LoomFlightDrop {
    public var scale: CGFloat, duration: Double, fadeDuration: Double, spring: Bool

    public init(scale: CGFloat = 1, duration: Double = 0.15, fadeDuration: Double? = nil, spring: Bool = false) {
        (self.scale, self.duration, self.fadeDuration, self.spring) = (scale, max(0.01, duration), max(0.01, fadeDuration ?? duration), spring)
    }

    public static let fade = LoomFlightDrop()

    public static func shrink(to scale: CGFloat, duration: Double, fadeDuration: Double) -> LoomFlightDrop {
        LoomFlightDrop(scale: scale, duration: duration, fadeDuration: fadeDuration, spring: true)
    }
    package struct Track: Equatable {
        package let keyPath: String, to: CGFloat, curve: LoomCurve
    }

    package var tracks: [Track] {
        let curveKind = spring ? LoomSlideMotion.curve(over: duration).kind : .timing("easeInOut")
        let fade = Track(keyPath: "opacity", to: 0, curve: LoomCurve(kind: curveKind, duration: fadeDuration, delay: 0))
        return scale == 1 ? [fade] : [fade, Track(keyPath: "transform.scale", to: scale, curve: LoomCurve(kind: curveKind, duration: duration, delay: 0))]
    }

    public var span: Double { max(max(0.01, duration), max(0.01, fadeDuration)) }
}

extension Element {
    public var layoutFrameInRoot: CGRect { frameInRoot(from: frame) }

    package func frameInRoot(from start: CGRect, in root: Element? = nil, pose: (Element) -> CGAffineTransform? = { _ in nil }) -> CGRect {
        var r = start
        var child = self
        while child !== root, let x = child.parent {
            child = x
            if !x.kind.isTransparent {
                r.origin.x += x.frame.minX - (x.kind.isScroll ? x.scrollOffset.x : 0)
                r.origin.y += x.frame.minY - (x.kind.isScroll ? x.scrollOffset.y : 0)
                if let t = pose(x) { r = r.applying(t) }
            }
        }
        return r
    }
}
