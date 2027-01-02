import LoomCoreAnimationCA
import LoomCore

extension CALayer: LoomGlassMemberLayer {
    var unpressedShift: CGPoint? {
        guard let pressed = self as? LoomLayer, pressed.pressTransform != nil else { return nil }
        return CGPoint(x: position.x - anchorPoint.x * bounds.width - bounds.minX,
                       y: position.y - anchorPoint.y * bounds.height - bounds.minY)
    }
}

extension LoomSpring {
    init(_ parameters: LoomGlassPressSpringParameters) {
        self.init(mass: parameters.mass, stiffness: parameters.stiffness, damping: parameters.damping)
    }

    static let liftOn = LoomSpring(LoomGlassPressSpringParameters.liftOn)
    static let liftOff = LoomSpring(LoomGlassPressSpringParameters.liftOff)

    static let pressScale: LoomSpring = {
        let spring = CASpringAnimation.press("transform", on: true)
        let scaled = GlassInteractionPlan.scaledPressSpring(mass: spring.mass, stiffness: spring.stiffness, damping: spring.damping,
                                                             settlingDuration: spring.duration, targetDuration: GlassPressDispatchPolicy.duration)
        return LoomSpring(mass: scaled.mass, stiffness: scaled.stiffness, damping: scaled.damping)
    }()

    func press(from: CATransform3D, to: CATransform3D) -> CAAnimation {
        let curve = LoomCurve(kind: .spring(mass: Double(mass), stiffness: Double(stiffness), damping: Double(damping)), duration: 0, delay: 0)
        let a = curve.animation(keyPath: "transform", from: NSValue(caTransform3D: from), to: NSValue(caTransform3D: to))
        a.fillMode = .both
        return a
    }
}

enum LoomGlassTouch {
    static let key = LoomGlassTouchPolicy.animationKey

    static func transform(size: CGSize, tracking: Bool, stretch: CGPoint, lift: Double = 4) -> CATransform3D {
        transform(LoomGlassTouchPlan.stretch(size: size, tracking: tracking, delta: stretch, lift: lift))
    }

    static func transform(_ s: LoomGlassStretch) -> CATransform3D { CATransform3D(s.transform) }

    static func apply(_ l: LoomLayer, _ press: CATransform3D?, spring: LoomSpring?) {
        l.pressTransform = press
        let style = l.owner.flatMap { LoomPluginLayerPose.local($0, $0.style, pose: true) } ?? CATransform3DIdentity
        let target = press.map { CATransform3DConcat(style, $0) } ?? style
        LoomLayerTransaction.begin(animated: false)
        let from = l.presentation()?.transform ?? l.transform
        l.removeAnimation(forKey: key)
        l.transform = target
        if LoomGlassTouchPolicy.shouldAnimatePress(hasSpring: spring != nil, transformsEqual: CATransform3DEqualToTransform(from, target)), let spring {
            l.add(spring.press(from: from, to: target), forKey: key)
        }
        LoomLayerTransaction.commit()
        if let tier = l.surface?.hostedGlass?.group {
            LoomGlassMemberPress.apply(to: l, in: tier, transform: press ?? CATransform3DIdentity, spring: spring)
        }
    }
}

extension CASpringAnimation {
    static func press(_ keyPath: String, on: Bool) -> CASpringAnimation {
        let parameters = GlassPressDispatchPolicy.spring
        let spring = CASpringAnimation(keyPath, mass: parameters.mass, stiffness: parameters.stiffness, damping: parameters.damping)
        let playback = GlassPressDispatchPolicy.playback(settlingDuration: spring.duration, pressed: on)
        spring.speed = playback.speed
        spring.isRemovedOnCompletion = playback.remove
        spring.fillMode = .forwards
        return spring
    }
}
