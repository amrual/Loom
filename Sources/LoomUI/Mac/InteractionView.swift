import LoomApp; import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

final class LoomInteractionLayer: CALayer {
    var onOpacity: (() -> Void)?

    override var opacity: Float { didSet { if opacity != oldValue { onOpacity?() } } }
}

extension [CALayer] {
    func roundness(of size: CGSize) -> CGFloat? {
        flatMap { [$0] + ($0.sublayers ?? []) }.first { $0.cornerRadius > 0 && $0.bounds.size == size }?.cornerRadius
    }
}

extension CALayer {
    var rustGlassLayer: LoomLayer? { sublayers?.first as? LoomLayer }
}

extension [CALayer] {
    private static let still: CABasicAnimation = {
        let a = CABasicAnimation(keyPath: "transform")
        a.duration = 0.001
        return a
    }()

    @discardableResult
    func press(frame: CGRect, in content: CALayer, _ press: CATransform3D, by motion: CAAnimation?, forKey key: String, spring: LoomSpring?) -> Bool {
        for layer in self {
            guard let space = layer.superlayer, let a = (motion ?? Self.still).copy() as? CABasicAnimation else { continue }
            let glass = layer.rustGlassLayer
            let position = glass?.surface?.hostedGlass?.group == nil ? layer.position : CGPoint(x: layer.frame.midX, y: layer.frame.midY)
            let shift = LoomGlassPressGeometry.translation(position: position, center: space.convert(CGPoint(x: frame.midX, y: frame.midY), from: content), offset: CGPoint(x: press.m41, y: press.m42), scaleX: press.m11, scaleY: press.m22)
            var target = CATransform3DMakeScale(press.m11, press.m22, 1)
            (target.m41, target.m42) = (shift.x, shift.y)
            if let glass, let tier = glass.surface?.hostedGlass?.group {
                glass.pressTransform = CATransform3DIsIdentity(press) ? nil : press
                LoomGlassMemberPress.apply(to: glass, in: tier, transform: target, spring: spring)
                continue
            }
            a.fromValue = NSValue(caTransform3D: CATransform3DConcat(layer.presentation()?.transform ?? layer.transform, CATransform3DInvert(layer.transform)))
            a.toValue = NSValue(caTransform3D: target)
            (a.isAdditive, a.fillMode, a.isRemovedOnCompletion) = (true, .both, CATransform3DIsIdentity(press))
            layer.add(a, forKey: key)
        }
        return !isEmpty
    }
}

public extension LoomPageView {
    @discardableResult
    func pressRow(_ e: Element, on: Bool) -> Bool {
        guard let page = self as? LoomMacPageView, let layer else { return false }
        let scaling = LoomPressFeedback.scaling(of: e, pressed: on, allowed: LoomPlatformView.allowsPressScaling), scale = on ? e.style.pressScale : 1
        let scaled = scaling == .animated && page.layers(of: e)?.drawn.press(frame: e.frame, in: layer, CATransform3DMakeScale(scale, scale, 1), by: CASpringAnimation.press("transform", on: on), forKey: "loom.pressScale", spring: .pressScale) == true
        return scaled || scaling == .switchedOff
    }
}
