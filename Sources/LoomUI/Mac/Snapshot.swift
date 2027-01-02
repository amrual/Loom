import CLoomMacDisplay
import Foundation
import LoomCore
import LoomCoreAnimationCA

extension CALayer: AutomationSnapshotLayer {}

extension LoomPageView {
    public func snapshotImage(scale: CGFloat) -> CGImage? {
        snapshotImage(scale: scale, drawsNativeControls: false, space: LoomRasterSpace.sRGB)
    }

    @_spi(LoomTools) public func snapshotImage(scale: CGFloat, drawsNativeControls: Bool, space: CGColorSpace = LoomRasterSpace.sRGB) -> CGImage? {
        guard let direct = self as? LoomMacPageView else { return nil }
        direct.updateNow()
        let content = direct.content
        let size = bounds.size
        guard let (w, h, scale) = AutomationSnapshotPlan.viewPixels(size: size, scale: scale) else { return nil }
        guard let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        ctx.setFillColor(theme.color(nil, default: "background"))
        ctx.fill(CGRect(x: 0, y: 0, width: w, height: h))
        ctx.scaleBy(x: scale, y: scale)
        let flippedSpace = !content.isGeometryFlipped && isFlipped
        if flippedSpace {
            ctx.translateBy(x: 0, y: size.height)
            ctx.scaleBy(x: 1, y: -1)
        }
        LoomLayerTransaction.flush()
        let lower = direct.display.lowerRoot, upper = direct.display.upperRoot
        let roots = [content, lower, upper]
        let shaderFrames = LoomShaders.snapshotFrames(under: roots)
        defer { LoomLayerTransaction.still { shaderFrames.forEach { $0.removeFromSuperlayer() } } }
        var scenes: [CALayer] = []
        LoomLayerTransaction.still { scenes = LoomSceneLayer.stills(under: roots) }
        defer { LoomLayerTransaction.still { scenes.forEach { $0.removeFromSuperlayer() } } }
        lower.render(in: ctx)
        AutomationSnapshotPlan.withOrderedLayers(content, withoutActions: LoomLayerTransaction.still) { content.render(in: ctx) }
        upper.render(in: ctx)
        return ctx.makeImage()
    }
}
