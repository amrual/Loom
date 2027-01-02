import Foundation

public struct LoomGlassPressSpringParameters: Equatable {
    public let mass, stiffness, damping: CGFloat

    public init(mass: CGFloat, stiffness: CGFloat, damping: CGFloat) { (self.mass, self.stiffness, self.damping) = (mass, stiffness, damping) }

    public static let liftOn = Self(mass: 1.36, stiffness: 568, damping: 39.7)
    public static let liftOff = Self(mass: 2, stiffness: 460, damping: 21.8)
}
