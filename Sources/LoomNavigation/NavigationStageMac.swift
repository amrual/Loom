import AppKit
import CLoomBridge
import Foundation
import LoomBridge
import LoomCore
import LoomCoreAnimation
import LoomCoreAnimationCA

package extension LoomHost {
    var stageOpacity: Float {
        get { hostLayer?.opacity ?? 1 }
        set { hostLayer?.opacity = newValue }
    }

    func moveOnStage(to origin: CGPoint) { appKitView?.setFrameOrigin(origin) }
}

extension LoomHost {
    var stageView: NSView? { appKitView }
}

private final class StageSlideDelegate: NSObject, CAAnimationDelegate {
    var completion: ((Bool) -> Void)?
    init(_ completion: ((Bool) -> Void)?) { self.completion = completion }
    func animationDidStop(_ anim: CAAnimation, finished flag: Bool) { completion?(flag) }
}

private extension LoomAnimationTiming {
    func stageAnimation(keyPath: String) -> CABasicAnimation {
        let timing: CAMediaTimingFunction
        switch kind {
        case let .timing(name): timing = CAMediaTimingFunction(name: CAMediaTimingFunctionName(rawValue: name))
        case let .bezier(x1, y1, x2, y2): timing = CAMediaTimingFunction(controlPoints: Float(x1), Float(y1), Float(x2), Float(y2))
        case .spring: return CASpringAnimation.navigation(keyPath: keyPath, duration: duration)
        }
        let animation = CABasicAnimation(keyPath, seconds: duration, curve: timing)
        return animation
    }
}

extension NSView {
    var hasStageLayer: Bool { layer != nil }
    var isSliding: Bool { layer?.animation(forKey: "position") != nil }
    var slid: CGPoint? { nil }
    var shownFrame: CGRect { layer?.presentation()?.frame ?? frame }
    var isFading: Bool { layer?.animation(forKey: "opacity") != nil }
    var shownOpacity: Double { Double((layer?.presentation() ?? layer)?.opacity ?? 1) }

    private func addStageAnimation(_ timing: LoomAnimationTiming, key: String, keyPath: String? = nil, from: Any, to: Any, additive: Bool = false, delegate: CAAnimationDelegate? = nil) {
        guard let layer else { return }
        let animation = timing.stageAnimation(keyPath: keyPath ?? key)
        animation.fromValue = from
        animation.toValue = to
        animation.fillMode = .forwards
        animation.isAdditive = additive
        animation.delegate = delegate
        layer.add(animation, forKey: key)
    }

    func stopSliding() {
        guard layer?.animation(forKey: "position")?.delegate is StageSlideDelegate else { return }
        layer?.removeAnimation(forKey: "position")
    }

    func stopFading() { layer?.removeAnimation(forKey: "opacity") }

    func slide(from offset: CGPoint, _ timing: LoomAnimationTiming, completion: ((Bool) -> Void)?) {
        guard layer != nil else {
            completion?(true)
            return
        }
        addStageAnimation(timing, key: "position", from: NSValue(point: offset), to: NSValue(point: .zero), additive: true, delegate: StageSlideDelegate(completion))
    }

    func fade(from start: Double, to target: Double, _ timing: LoomAnimationTiming, completion: ((Bool) -> Void)?) {
        guard let layer else { return }
        addStageAnimation(timing, key: "opacity", from: Float(start), to: Float(target), delegate: completion.map(LoomAnimationCompletion.init))
        layer.opacity = Float(target)
    }

    func place(in next: CGRect, _ timing: LoomAnimationTiming?) {
        guard let timing, timing.duration > 0, let layer else {
            layer?.removeAnimation(forKey: "loom.header.position")
            layer?.removeAnimation(forKey: "loom.header.bounds")
            frame = next
            return
        }
        let presentation = layer.presentation() ?? layer, y = presentation.position.y, bounds = presentation.bounds
        LoomLayerTransaction.begin(animated: false)
        frame = next
        if y != layer.position.y { addStageAnimation(timing, key: "loom.header.position", keyPath: "position.y", from: y, to: layer.position.y) }
        if bounds.width != layer.bounds.width || bounds.height != layer.bounds.height { addStageAnimation(timing, key: "loom.header.bounds", keyPath: "bounds", from: NSValue(rect: bounds), to: NSValue(rect: layer.bounds)) }
        LoomLayerTransaction.commit()
    }

    func prepareStageReveal(_ attach: () -> Void) -> () -> Void {
        let layer = self.layer, detached = layer?.superlayer == nil, opacity = layer?.opacity ?? 1
        if detached { layer?.opacity = 0 }
        attach()
        if detached { LoomLayerTransaction.flush() }
        return { if detached { layer?.opacity = opacity } }
    }

    func makeStageUnderlay(in stageFrame: CGRect) -> LoomHostLayer? {
        guard let host = layer else { return nil }
        let underlay = CALayer()
        underlay.frame = CGRect(x: stageFrame.minX, y: -frame.minY, width: stageFrame.width, height: stageFrame.height)
        host.insertSublayer(underlay, at: 0)
        return underlay
    }
}

extension CASpringAnimation {
    static func navigation(keyPath: String, duration: TimeInterval) -> CASpringAnimation {
        let plan = NavigationLayout.spring(duration: duration)
        let spring = CASpringAnimation(keyPath, mass: plan.mass, stiffness: plan.stiffness, damping: plan.damping, seconds: plan.duration, playedIn: duration)
        spring.timingFunction = CAMediaTimingFunction(name: .init(rawValue: plan.curve))
        return spring
    }
}

extension LoomModalTransition {
    public struct Settings {
        let reduceMotion: () -> Bool
        let durationScale: () -> Double
        let configureMask: (CAShapeLayer) -> Void
        let prepareViews: ([LoomHost], () -> Void) -> () -> Void
        let makeDelegate: (@escaping (Bool) -> Void) -> CAAnimationDelegate

        public init(reduceMotion: @escaping () -> Bool, durationScale: @escaping () -> Double,
                    configureMask: @escaping (CAShapeLayer) -> Void,
                    prepareViews: @escaping ([LoomHost], () -> Void) -> () -> Void,
                    makeDelegate: @escaping (@escaping (Bool) -> Void) -> CAAnimationDelegate) {
            self.reduceMotion = reduceMotion
            self.durationScale = durationScale
            self.configureMask = configureMask
            self.prepareViews = prepareViews
            self.makeDelegate = makeDelegate
        }
    }

    public static func run(host: LoomHost, liveContent: LoomHost?, restoreLiveContent: ((LoomHost) -> Void)?, controlImage: CGImage?, backgroundColor: CGColor?, borderWidth: CGFloat, borderColor: CGColor?, cornerRadius: CGFloat, controlCornerRadius: CGFloat, controlCorners: CACornerMask, control: CGRect, modal: CGRect, opening: Bool, liveControl: (layer: CALayer, host: LoomHost)? = nil, startingFrame: CGRect? = nil, settings: Settings, completion: @escaping () -> Void) -> LoomModalTransition? {
        let content = liveContent.flatMap { $0.frame.size.width >= 1 && $0.frame.size.height >= 1 ? $0 : nil }
        let size = content?.frame.size ?? .zero, anchor = content?.hostLayer?.anchorPoint ?? .zero
        let skin = Skin(controlImage: controlImage, backgroundColor: backgroundColor, borderWidth: borderWidth, borderColor: borderColor, cornerRadius: cornerRadius, controlCornerRadius: controlCornerRadius, controlCorners: controlCorners)
        let landing = liveControl.map { live in
            let ends = [0, 1].map { live.host.point(CGPoint(x: $0, y: $0), from: host) }.map { LoomModalPoint(x: $0.x, y: $0.y) }
            return LoomModalLanding(frame: .init(live.host.rect(control, from: host)), viewport: .init(live.host.visibleBounds), origin: ends[0], unit: ends[1], live: true)
        }
        let capacity = trackCapacity
        var frames = Array(repeating: ModalMorphFrame(), count: capacity)
        let start = loom_modal_player(skin.style, .init(control), .init(modal), opening, .init(startingFrame ?? .zero), startingFrame != nil,
            .init(width: size.width, height: size.height), .init(x: anchor.x, y: anchor.y), landing ?? .init(), settings.reduceMotion(), true, settings.durationScale(), &frames, capacity)
        guard let player = try? LoomBridgeObject(start.answer),
              let views = ModalMorphViews(host: host, modal: modal, content: content, restore: restoreLiveContent) else {
            completion()
            return nil
        }
        let transition = LoomModalTransition(views, player: player, skin: skin, control: control, opening: opening, landingLayer: liveControl?.layer, settings: settings, completion: completion)
        transition.start(start.track, Array(frames.prefix(start.track.count)))
        return transition
    }

    public static func displayedBounds(_ view: LoomHost) -> CGRect {
        let bounds = view.bounds
        guard let layer = view.hostLayer else {
            return bounds
        }
        let transform = (layer.presentation() ?? layer).transform
        guard CATransform3DIsAffine(transform) else {
            return bounds
        }
        return ModalMorphFrame.displayedBounds(bounds, layerSize: layer.bounds.size, anchor: layer.anchorPoint, transform: CATransform3DGetAffineTransform(transform))
    }
}

final class ModalMorphViews {
    private struct Home {
        let parent: LoomHost?
        var frame: CGRect
        let unpin: () -> Void
    }

    let bubble: CALayer
    let shadow: CALayer
    let scale: CGFloat
    private let host: LoomHost
    private let bubbleView: LoomHost
    private let shadowView: LoomHost
    private var content: LoomHost?
    private var restore: ((LoomHost) -> Void)?
    private var home: Home?

    init?(host: LoomHost, modal: CGRect, content: LoomHost?, restore: ((LoomHost) -> Void)?) {
        guard let bubble = LoomLayerHost.make(frame: modal), let shadow = LoomLayerHost.make(frame: modal) else { return nil }
        (bubbleView, self.bubble) = bubble
        (shadowView, self.shadow) = shadow
        self.shadow.shadowColor = CGColor(gray: 0, alpha: 1)
        self.host = host
        self.content = content
        self.restore = restore
        scale = host.owningWindow?.backingScaleFactor ?? 2
    }

    var hostLayer: CALayer? { host.hostLayer }
    var contentLayer: CALayer? { content?.hostLayer }
    var contentSize: CGSize? { content?.frame.size }

    func attach(_ control: CALayer, prepare: (([LoomHost], () -> Void) -> () -> Void)?) -> () -> Void {
        let attach = {
            self.host.addHost(self.shadowView)
            self.host.addHost(self.bubbleView)
            self.bubble.addSublayer(control)
        }
        if let prepare { return prepare([shadowView, bubbleView], attach) }
        attach()
        return {}
    }

    func holdContent() {
        guard let content else { return }
        home = Home(parent: content.parentHost, frame: content.frame, unpin: content.pinSize())
        content.frame = CGRect(origin: .zero, size: content.frame.size)
        bubbleView.addHost(content)
    }

    func resize(to modal: CGRect, contentSize: CGSize) {
        bubbleView.frame = modal
        shadowView.frame = modal
        guard let content else { return }
        content.frame = CGRect(origin: .zero, size: contentSize)
        home?.frame.size = contentSize
        content.layoutNow()
    }

    func returnContent() {
        guard let content, let home else { return }
        home.unpin()
        content.frame = home.frame
        if let restore { restore(content) } else { home.parent?.addHost(content) }
        self.content = nil
        self.home = nil
        restore = nil
    }

    func remove() {
        bubbleView.removeFromSuperview()
        shadowView.removeFromSuperview()
    }
}
