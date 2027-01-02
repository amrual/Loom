import Foundation

#if !canImport(CoreGraphics)
public typealias CGAffineTransform = LoomTransform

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
