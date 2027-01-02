import CLoomBridge
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomGeometry

public final class LoomNavigationStage: LoomStageView {
    package var drag: (active: ObjectIdentifier, previous: ObjectIdentifier, width: CGFloat, distance: CGFloat, rest: CGFloat, start: CGFloat, previousRest: CGFloat, depth: CGFloat, full: Bool)?
    public var swipeBackUsesDistanceThreshold = false

    func attach(_ host: LoomHost) {
        if let view = host.stageView { addSubview(view) }
    }

    func insert(_ host: LoomHost, above: Bool, relativeTo other: LoomHost?) {
        guard let view = host.stageView else { return }
        addSubview(view, positioned: above ? .above : .below, relativeTo: other?.stageView)
    }

    public func prepareTransition(to incoming: LoomHost, from outgoing: LoomHost, isPush: Bool, updateHeaders: () -> Void) -> () -> Void {
        guard let view = incoming.stageView else { return {} }
        let relative = outgoing.stageView?.superview === self ? outgoing : nil
        return view.prepareStageReveal {
            insert(incoming, above: isPush, relativeTo: relative)
            updateHeaders()
        }
    }

    func underlay(in page: LoomHost) -> LoomHostLayer? { page.stageView?.makeStageUnderlay(in: frame) }

    public static func dismissHeader(_ view: LoomHost, height: CGFloat, animated: Bool) {
        let motion = headerMotion
        guard let header = view.stageView else { return view.removeFromSuperview() }
        let id = UInt64(UInt(bitPattern: ObjectIdentifier(header)))
        let step = loom_nav_header_departure(id, .init(model: view.frame.minY, target: height, shown: 0, duration: motion.duration,
            animated: animated, layer: header.hasStageLayer, running: false, fade: false))
        guard step.animate else {
            if step.stop { header.stopSliding() }
            return view.removeFromSuperview()
        }
        view.moveOnStage(to: CGPoint(x: header.frame.minX, y: header.frame.minY - step.travel))
        header.slide(from: CGPoint(x: 0, y: step.travel + (header.slid?.y ?? 0)), LoomAnimationTiming(kind: motion.timing.kind, duration: motion.duration, delay: 0)) { [weak header] _ in
            guard loom_nav_header_done(id, step.turn) else { return }
            header?.removeFromSuperview()
        }
    }

    public func setPageFrame(_ frame: CGRect, for page: LoomHost, animated: Bool) {
        guard let view = page.stageView, view.frame != frame else { return }
        let motion = Self.headerMotion
        view.place(in: frame, animated && view.hasStageLayer ? LoomAnimationTiming(kind: motion.timing.kind, duration: motion.duration, delay: 0) : nil)
    }

    public static func move(_ host: LoomHost, to x: CGFloat, duration: TimeInterval, animated: Bool = true, curve: LoomStageCurve? = nil, timing: LoomStageTiming? = nil, completion: ((Bool) -> Void)? = nil) {
        guard let view = host.stageView else { return completion?(false) ?? () }
        let model = view.frame.minX, layer = view.hasStageLayer, running = view.isSliding
        let shown = layer && running && x.isFinite ? view.shownFrame.minX : model
        let step = loom_nav_header_departure(0, .init(model: model, target: x, shown: shown, duration: duration,
            animated: animated, layer: layer, running: running, fade: false))
        guard step.accepted else { return completion?(false) ?? () }
        if step.stop { view.stopSliding() }
        host.moveOnStage(to: CGPoint(x: step.to, y: view.frame.minY))
        guard step.animate else { return completion?(true) ?? () }
        view.slide(from: CGPoint(x: step.travel, y: 0), animation(duration, curve, timing), completion: completion)
    }

    public static func fade(_ host: LoomHost, to value: Float, duration: TimeInterval, animated: Bool = true, curve: LoomStageCurve? = nil, timing: LoomStageTiming? = nil) {
        guard let view = host.stageView else { return }
        let model = Double(host.stageOpacity), layer = view.hasStageLayer, running = view.isFading
        let shown = layer && running && value.isFinite ? view.shownOpacity : model
        let step = loom_nav_header_departure(0, .init(model: model, target: Double(value), shown: shown, duration: duration,
            animated: animated, layer: layer, running: running, fade: true))
        guard step.accepted else { return }
        if step.animate { return view.fade(from: step.from, to: step.to, animation(duration, curve, timing), completion: nil) }
        if step.stop { view.stopFading() }
        host.stageOpacity = Float(step.to)
    }

    private static func animation(_ duration: TimeInterval, _ curve: LoomStageCurve?, _ timing: LoomStageTiming?) -> LoomAnimationTiming {
        LoomAnimationTiming(kind: timing?.kind ?? curve?.kind ?? NavigationLayout.timing(duration: duration).kind, duration: duration, delay: 0)
    }
}
