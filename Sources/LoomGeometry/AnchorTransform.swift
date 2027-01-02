import Foundation

extension LoomTransform3D {
    public static func anchorPoint(_ anchor: CGPoint, in bounds: CGRect) -> CGPoint {
        CGPoint(
            x: bounds.origin.x + anchor.x * bounds.size.width,
            y: bounds.origin.y + anchor.y * bounds.size.height
        )
    }
}
