import Foundation
import LoomCore
import LoomCoreAnimation
import LoomCoreAnimationCA
import LoomGeometry

final class LoomRevealMask: LoomActionlessShape {}

enum LoomSharedMove {
    static var additivePosition = LoomMoveTemplate(
        "position",
        make: { key, from, curve in curve.animation(keyPath: key, from: from, to: NSValue(point: .zero), additive: true) },
        reuse: { (animation: CABasicAnimation, from: Any?) -> CAAnimation in animation.fromValue = from; return animation })
}

extension CALayer {
    func loomFrame(in ancestor: CALayer) -> CGRect {
        loomPlainOrigin(in: ancestor).map { CGRect(origin: $0, size: bounds.size) } ?? convert(bounds, to: ancestor)
    }

    fileprivate func loomPlainOrigin(in ancestor: CALayer) -> CGPoint? {
        var origin = CGPoint.zero
        var current: CALayer? = self
        while let node = current, node !== ancestor {
            let b = node.bounds
            guard b.origin == .zero else { return nil }
            if let loom = node as? LoomMotionLayer {
                guard !loom.modelHasTransform, !loom.modelHasSublayerTransform else { return nil }
                let pos = node.position
                origin.x += pos.x - b.width * loom.modelAnchorPoint.x
                origin.y += pos.y - b.height * loom.modelAnchorPoint.y
            } else {
                guard CATransform3DIsIdentity(node.transform), CATransform3DIsIdentity(node.sublayerTransform) else { return nil }
                let f = node.frame
                origin.x += f.minX
                origin.y += f.minY
            }
            current = node.superlayer
        }
        guard current === ancestor, ancestor.bounds.origin == .zero else { return nil }
        return origin
    }
}
