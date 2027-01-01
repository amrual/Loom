import Foundation
import LoomGeometry

package struct LoomGlassLensLayout {
    package let surfaceFrame: CGRect
    package let backdropFrame: CGRect
    package let contentBounds: CGRect
    package let fieldBounds: CGRect
    package let scale: CGFloat
    package let opacity: Float
    package let cornerRadius: CGFloat
    package let backdropDisplacement: CGFloat
    package let backdropEffectHeight: CGFloat
    package let innerRefractionAmount: CGFloat
    package let innerRefractionHeight: CGFloat
    package let shadowAmount: CGFloat
    package let aberrationAmount: CGFloat
    package let aberrationOffset: CGFloat
    package let edgeStart: CGFloat

    package init(frame: CGRect, progress: CGFloat, canvasSize: CGSize, scale: CGFloat, renderOutset: CGFloat) {
        let radius = frame.height / 2
        let bounds = CGRect(origin: .zero, size: frame.size)
        surfaceFrame = frame
        backdropFrame = frame.insetBy(dx: -renderOutset, dy: -renderOutset)
        contentBounds = bounds
        fieldBounds = bounds.insetBy(dx: -renderOutset, dy: -renderOutset)
        self.scale = scale
        opacity = Float(progress)
        cornerRadius = radius
        backdropDisplacement = 9 * progress
        backdropEffectHeight = canvasSize.height * 0.75
        innerRefractionAmount = -0.3 * radius
        innerRefractionHeight = 0.2 * radius
        shadowAmount = 0.5 * radius
        aberrationAmount = frame.height / 19
        aberrationOffset = radius / 0.9
        edgeStart = -0.4 * radius
    }
}
