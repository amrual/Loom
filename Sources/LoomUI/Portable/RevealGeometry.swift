import CLoomBridge
import LoomCore
import Foundation

public struct LoomRevealGeometry: Equatable {
    public var viewport: CGFloat, insetTop: CGFloat, insetBottom: CGFloat, contentHeight: CGFloat, scale: CGFloat

    public init(viewport: CGFloat, insetTop: CGFloat, insetBottom: CGFloat, contentHeight: CGFloat, scale: CGFloat) {
        (self.viewport, self.insetTop, self.insetBottom, self.contentHeight, self.scale) = (viewport, insetTop, insetBottom, contentHeight, scale)
    }

    public func centeredOffset(rowY: CGFloat, rowHeight: CGFloat) -> CGFloat? {
        let target = loom_reveal_center(viewport, insetTop, insetBottom, contentHeight, scale, rowY, rowHeight)
        return target.isNaN ? nil : target
    }
}
