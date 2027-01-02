#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public struct LoomShownMask: Equatable {
    public var frame: CGRect, radius: CGFloat
    public let isInverted: Bool
    public var isContinuous = false
    public var fade: [Double]?
    public var path: LoomShapePath?
}

extension SimpleLayer {
    func show(_ clip: LoomKeyframeMask) {
        frame = clip.rect.insetBy(dx: -borderWidth, dy: -borderWidth)
        cornerRadius = CGFloat(clip.radius) + borderWidth
    }

    private static let shapeMaskName = "loom.shapeMask"
    var shapeMask: LoomShapeLayer? { (mask as? LoomShapeLayer).flatMap { $0.name == Self.shapeMaskName ? $0 : nil } }

    func cut(by path: LoomShapePath, size: CGSize) {
        guard mask == nil || shapeMask != nil else { return }
        let shape = shapeMask ?? LoomShapeLayer()
        (shape.name, shape.frame.size, shape.path) = (Self.shapeMaskName, size, path)
        if mask == nil { mask = shape }
    }
}

public extension SimpleLayer {
    var shownMask: LoomShownMask? {
        guard let mask, runs?.pose.transition == nil else { return nil }
        if let slotFade { return slotFade.shownFade.map { LoomShownMask(frame: slotFade.runFrame, radius: 0, isInverted: false, fade: $0) } }
        if let path = shapeMask?.path { return LoomShownMask(frame: mask.runFrame, radius: 0, isInverted: false, path: path) }
        guard mask.name == LoomKeyframeMask.layerName else { return nil }
        let ring = mask.borderWidth, outer = mask.runFrame
        let size = CGSize(width: max(0, outer.width - 2 * ring), height: max(0, outer.height - 2 * ring))
        let frame = CGRect(x: outer.midX - size.width / 2, y: outer.midY - size.height / 2, width: size.width, height: size.height)
        return LoomShownMask(frame: frame, radius: max(0, mask.cornerRadius - ring), isInverted: mask.backgroundColor == nil, isContinuous: mask.cornerCurve == .continuous)
    }

    var shownCut: LoomShownMask? {
        guard masksToBounds, shownContent != nil, shownCornerRadius > 0, maskedCorners == .all else { return nil }
        return LoomShownMask(frame: CGRect(origin: .zero, size: runFrame.size), radius: shownCornerRadius, isInverted: false)
    }
}

public extension LoomHostView {
    var shownMask: LoomShownMask? { (backing as? LoomViewLayer)?.shownMask }
    var shownCut: LoomShownMask? { (backing as? LoomViewLayer)?.shownCut }
    var shownCornerRadius: CGFloat { (backing as? LoomViewLayer)?.shownCornerRadius ?? cornerRadius }
}
#endif
