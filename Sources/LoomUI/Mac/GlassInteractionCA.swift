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

    static func pull(_ element: Element, in view: LoomView, at start: CGPoint) -> LoomGlassPull? {
        LoomGlassPull(element: element, start: start) { [weak element, weak view] point, animated in
            guard let e = element, let view else { return false }
            let layer = e.renderObject as? LoomLayer, p = point ?? start
            switch LoomGlassTouchPolicy.decide(start: start, point: p, tracking: point != nil, animated: animated,
                hasLayer: layer != nil || view.rustPage?.isLive == true, isInteractive: LoomGlassTouchPlan.isInteractive(e),
                layerSize: layer?.bounds.size ?? view.rect(of: e).size) {
            case let .missingLayer(release):
                if release { view.followGlassPress(e, press: nil, spring: nil) }
            case let .apply(stretch, motion):
                let press = stretch.map(transform)
                if let layer { apply(layer, press, spring: motion.spring) }
                view.followGlassPress(e, press: press, spring: motion.spring)
            }
            return true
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

extension LoomView {
    private func pressGlass(on page: LoomRustPage, id: String, transform: CATransform3D?, spring: LoomSpring?) -> Bool {
        page.flushPendingSync()
        let shown = page.layers(id: id)
        if let pane = page.pane(id), let tier = pane.surface?.hostedGlass?.group, !shown.contains(where: { $0.rustGlassLayer === pane }) {
            followMedia(in: .string(id), on: pane, press: transform, spring: spring)
            LoomGlassMemberPress.apply(to: pane, in: tier, transform: transform ?? CATransform3DIdentity, spring: spring)
            return true
        }
        guard let frame = page.rect(of: id, skipHidden: true) else { return false }
        return pressRustGlass(shown, target: .string(id), frame: viewRect(fromProjection: frame), press: transform, spring: spring)
    }

    @discardableResult
    public func pressGlass(id: String, transform: CATransform3D, spring: LoomSpring?) -> Bool {
        let transform = reducesControlMotion ? CATransform3DIdentity : transform
        guard let page = rustPage, glassLayer(id: id) != nil else { return false }
        return pressGlass(on: page, id: id, transform: transform, spring: spring)
    }

    public static func glassPressTransform(size: CGSize, stretch: CGPoint) -> CATransform3D {
        LoomGlassTouch.transform(size: size, tracking: true, stretch: stretch)
    }

    @discardableResult
    public func pressGlass(id: String, transform: CATransform3D?, motion: LoomGlassPressMotion) -> Bool {
        let transform = reducesControlMotion ? nil : transform
        guard let page = rustPage else { return false }
        return pressGlass(on: page, id: id, transform: transform, spring: motion.spring)
    }
}
