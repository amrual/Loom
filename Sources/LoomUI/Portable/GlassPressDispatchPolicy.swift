import Foundation
import LoomCore

enum GlassPressDispatchPolicy {
    static let spring = LoomGlassPressSpringParameters(
        mass: CGFloat(LoomPressFeedback.spring.mass), stiffness: CGFloat(LoomPressFeedback.spring.stiffness), damping: CGFloat(LoomPressFeedback.spring.damping)
    )
    static let duration = LoomPressFeedback.springDuration

    static func playback(settlingDuration: Double, pressed: Bool) -> (speed: Float, remove: Bool) {
        (Float(settlingDuration / duration), !pressed)
    }

    static func endpoints<T>(pressed: Bool, identity: T, target: T) -> (from: T, to: T) {
        pressed ? (identity, target) : (target, identity)
    }
}
