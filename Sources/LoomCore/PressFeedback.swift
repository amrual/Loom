import Foundation
import LoomGeometry

public enum LoomPressScaling {
    case none
    case switchedOff
    case animated
}

public enum LoomPressFeedback {
    public static let spring = (mass: 5.0, stiffness: 900.0, damping: 88.0)
    public static let springDuration = 0.3
    public static let springCurve = LoomSpringCurve(mass: spring.mass, stiffness: spring.stiffness, damping: spring.damping, settlingIn: springDuration)

    public static func remaining(after elapsed: Double) -> Double {
        elapsed < springDuration ? springCurve.remaining(at: max(0, elapsed)) : 0
    }

    public static func applies(to e: Element) -> Bool {
        switch e.kind {
        case .toggle, .slider, .stepSlider, .segments, .chart, .chartPreview, .chartLegend: return false
        default: return true
        }
    }

    public static func scaling(of e: Element, pressed: Bool, allowed: Bool) -> LoomPressScaling {
        guard e.style.pressScale != 1 else { return .none }
        return pressed && !allowed ? .switchedOff : .animated
    }
}

public struct LoomPressScale {
    public let from: CGFloat
    public let to: CGFloat

    public init?(_ scale: CGFloat, pressed: Bool, isDown: Bool, current: CGFloat? = nil, still: Bool = false) {
        guard pressed != isDown else { return nil }
        to = pressed ? scale : 1
        from = still ? to : pressed ? current ?? 1 : scale
    }

    public func transforms(size: CGSize, anchor: CGPoint, backingScale: CGFloat) -> (from: LoomTransform3D, to: LoomTransform3D) {
        let pivot = PixelPivot(size: size, scale: backingScale).point
        let x = pivot.x - size.width * anchor.x, y = pivot.y - size.height * anchor.y
        func transform(_ scale: CGFloat) -> LoomTransform3D {
            LoomTransform3D(affine: LoomTransform(a: scale, b: 0, c: 0, d: scale, tx: x * (1 - scale), ty: y * (1 - scale)))
        }
        return (transform(from), transform(to))
    }
}
