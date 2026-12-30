import CLoomBridge
import Foundation

public enum LoomScrollNavigationPlan {
    public static let settle: Double = 9.23
    public static func spring(duration: Double, settle: Double = LoomScrollNavigationPlan.settle) -> LoomCurve {
        let s = loom_scroll_spring(duration, settle)
        return LoomCurve(kind: .spring(mass: 1, stiffness: s.x, damping: s.y), duration: duration, delay: 0)
    }
}
