@_exported import enum LoomCore.LoomGlassPressMotion

enum LoomGlassTouchPolicy {
    static let animationKey = "loom.glassPress"

    static func shouldAnimatePress(hasSpring: Bool, transformsEqual: @autoclosure () -> Bool) -> Bool {
        hasSpring && !transformsEqual()
    }
}
