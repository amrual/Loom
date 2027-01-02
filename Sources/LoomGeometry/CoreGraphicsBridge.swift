import Foundation

#if !canImport(CoreGraphics)
public typealias CGAffineTransform = LoomTransform

public struct CGVector: Equatable, Hashable, Sendable {
    public var dx: CGFloat
    public var dy: CGFloat

    @inlinable public init() { self.init(dx: 0, dy: 0) }
    @inlinable public init(dx: CGFloat, dy: CGFloat) { (self.dx, self.dy) = (dx, dy) }
    @inlinable public init(dx: Int, dy: Int) { self.init(dx: CGFloat(dx), dy: CGFloat(dy)) }
    @inlinable public init(dx: Double, dy: Double) { self.init(dx: CGFloat(dx), dy: CGFloat(dy)) }

    public static let zero = CGVector()
}

public extension CGPoint {
    @inlinable func applying(_ t: LoomTransform) -> CGPoint {
        CGPoint(x: t.a * x + t.c * y + t.tx, y: t.b * x + t.d * y + t.ty)
    }
}

public extension CGSize {
    @inlinable func applying(_ t: LoomTransform) -> CGSize {
        CGSize(width: t.a * width + t.c * height, height: t.b * width + t.d * height)
    }
}

public extension CGRect {
    @inlinable func applying(_ t: LoomTransform) -> CGRect {
        t.isIdentity ? self : box { $0.applying(t) }
    }
}
#endif
