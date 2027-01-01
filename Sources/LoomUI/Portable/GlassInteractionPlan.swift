import Foundation

enum GlassInteractionPlan {
    struct SpringParameters: Equatable {
        let mass: Double
        let stiffness: Double
        let damping: Double
    }

    static func pressOffset(origin: CGPoint, moved: CGPoint) -> CGPoint {
        CGPoint(x: moved.x - origin.x, y: moved.y - origin.y)
    }

    static func scaledPressSpring(mass: Double, stiffness: Double, damping: Double, settlingDuration: Double, targetDuration: Double = 0.3) -> SpringParameters {
        let rate = settlingDuration / targetDuration
        return SpringParameters(mass: mass, stiffness: stiffness * rate * rate, damping: damping * rate)
    }
}

enum LoomGlassPressGeometry {
    static func translation(position: CGPoint, center: CGPoint, offset: CGPoint, scaleX: CGFloat, scaleY: CGFloat) -> CGPoint {
        CGPoint(x: (scaleX - 1) * (position.x - center.x) + offset.x,
                y: (scaleY - 1) * (position.y - center.y) + offset.y)
    }
}
