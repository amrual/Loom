import Foundation
import LoomCore
@_exported import enum LoomCore.LoomGlassPressMotion

enum LoomGlassTouchAction: Equatable {
    case missingLayer(release: Bool)
    case apply(LoomGlassStretch?, LoomGlassPressMotion)
}

enum LoomGlassTouchPolicy {
    static let animationKey = "loom.glassPress"

    static func decide(start: CGPoint, point: CGPoint, tracking: Bool, animated: Bool,
                       hasLayer: Bool,
                       isInteractive: @autoclosure () -> Bool, layerSize: @autoclosure () -> CGSize) -> LoomGlassTouchAction {
        func stretch(_ size: CGSize) -> LoomGlassStretch {
            let delta = LoomGlassTouchPlan.delta(from: start, to: point, tracking: tracking)
            return LoomGlassTouchPlan.stretch(size: size, tracking: tracking, delta: delta)
        }
        let motion = LoomGlassPressMotion(animated: animated, tracking: tracking)
        guard hasLayer else { return .missingLayer(release: !tracking) }
        return .apply(tracking && isInteractive() ? stretch(layerSize()) : nil, motion)
    }

    static func shouldSkipFollowPress(hasSpring: Bool, transformsEqual: @autoclosure () -> Bool) -> Bool {
        !hasSpring && transformsEqual()
    }

    static func shouldAnimatePress(hasSpring: Bool, transformsEqual: @autoclosure () -> Bool) -> Bool {
        hasSpring && !transformsEqual()
    }
}
