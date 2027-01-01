import Foundation
import LoomCore

final class LoomGradientLayer: LoomActionlessGradient {}

class LoomShapeLayer: LoomActionlessShape {}

final class LoomPathLayer: LoomShapeLayer {}

public enum LoomEffects {
    public static func shapeLayer(scale: CGFloat) -> CAShapeLayer {
        let layer = LoomPathLayer()
        layer.contentsScale = scale
        return layer
    }

    public static func gradientLayer(scale: CGFloat) -> CAGradientLayer {
        let layer = LoomGradientLayer()
        layer.contentsScale = scale
        return layer
    }

    public static func videoLayer() -> LoomVideoLayer {
        let layer = LoomVideoLayer()
        layer.delegate = LoomActionlessDelegate.shared
        return layer
    }

    static func pathTransform(_ path: CGPath, in bounds: CGRect, style: ElementStyle) -> CGAffineTransform {
        LoomEffectGeometry.pathTransform(boundingBox: path.boundingBoxOfPath, in: bounds, contentMode: style.contentMode)
    }
}

extension CAGradientLayer: LoomGradientSpaceLayer {
    func gradientExtent(in root: CALayer) -> (top: CGFloat, height: CGFloat)? {
        guard superlayer != nil else { return nil }
        return (convert(bounds, to: root).minY, bounds.height)
    }

    func showGradientColors(_ colors: [CGColor]?) {
        if colors != nil || self.colors != nil { self.colors = colors }
    }
}

extension LoomView {
    var gradientSpaceStore: LoomGradientSpaceStore { renderer.gradientSpaces }

    func gradientSpaceDidChange(_ name: String) { renderer.sampleGradients(only: name) }
}

extension LoomPageLayers {
    func sampleGradients(only name: String? = nil) {
        if gradientSpaces.hasBindings { LoomLayerTransaction.still { gradientSpaces.resample(in: root, only: name) } }
    }
}
