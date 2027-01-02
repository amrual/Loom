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
        let original = self as? LoomView, direct = self as? LoomMacPageView
        direct?.updateNow()
        guard let content = original?.content ?? direct?.content else { return nil }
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
        original?.rustPage?.prepareSnapshot()
        LoomLayerTransaction.flush()
        let raisedView = original?.raisedView
        let planes = original?.rustPage?.snapshotPlanes ?? direct.map { (lower: $0.display.lowerRoot, main: $0.content, upper: $0.display.upperRoot) }
        let main = planes?.main ?? content, lower = planes?.lower
        let roots: [CALayer] = [main, lower, planes?.upper ?? raisedView?.content].compactMap { $0 }
        let shaderFrames = LoomShaders.snapshotFrames(under: roots)
        defer { LoomLayerTransaction.still { shaderFrames.forEach { $0.removeFromSuperlayer() } } }
        var scenes: [CALayer] = []
        LoomLayerTransaction.still { scenes = LoomSceneLayer.stills(under: roots) }
        defer { LoomLayerTransaction.still { scenes.forEach { $0.removeFromSuperlayer() } } }
        lower?.render(in: ctx)
        AutomationSnapshotPlan.withOrderedLayers(main, withoutActions: LoomLayerTransaction.still) { main.render(in: ctx) }
        let composition = LoomSnapshotComposition(raised: raisedView)
        let controls = drawsNativeControls ? original?.snapshotControls ?? [] : []
        composition.render(controls: controls, belongsTo: { $0.isDescendant(of: $1) }, drawLayer: { view in
            (planes?.upper ?? view.content).render(in: ctx)
        }, drawControl: { view in
            if let (capture, image) = original?.snapshotControl(view, scale: scale, flippedSpace: flippedSpace) {
                ctx.draw(image, capture: capture)
            }
        })
        if raisedView == nil { planes?.upper.render(in: ctx) }
        return ctx.makeImage()
    }
}

private extension CGContext {
    func draw(_ image: CGImage, capture: LoomSnapshotCapture) {
        saveGState()
        clip(to: capture.clip)
        setAlpha(capture.alpha)
        if capture.flipped {
            translateBy(x: capture.frame.minX, y: capture.frame.maxY)
            scaleBy(x: 1, y: -1)
            draw(image, in: CGRect(origin: .zero, size: capture.frame.size))
        } else {
            draw(image, in: capture.frame)
        }
        restoreGState()
    }
}
