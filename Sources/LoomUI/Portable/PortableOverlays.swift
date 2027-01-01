#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

final class LoomOverlayLayer: SimpleLayer {}

public enum LoomLayerConceal {
    public static func hide(_ layers: [SimpleLayer], key: String, safety: TimeInterval? = nil) {
        for layer in layers {
            layer.concealed[key] = safety.map { LoomHostMotion.now() + $0 } ?? .infinity
            guard let safety else { continue }
            DispatchQueue.main.asyncAfter(deadline: .now() + safety) { [weak layer] in layer?.setNeedsDisplay() }
        }
    }

    public static func show(_ layers: [SimpleLayer], key: String) {
        for layer in layers { layer.concealed[key] = nil }
    }
}

extension LoomView {
    var isRightToLeftLayout: Bool { userInterfaceLayoutDirection == .rightToLeft }

    var effectsHost: SimpleLayer? {
        let host = LoomPresentationHost(frame: bounds)
        host.masksToBounds = false
        host.autoresizingMask = [.width, .height]
        host.layer?.zPosition = 10_000
        addSubview(host)
        return host.layer
    }

}

public extension LoomView {
    @discardableResult
    func releaseNativeControl(for element: Element) -> LoomNativeControl? {
        let item = pageSlot(element) ?? element
        guard let control = slots?.control(of: item), releaseNative(for: item) != nil else { return nil }
        return control
    }

    @discardableResult
    func adoptNative(_ control: LoomNativeControl, forElementId id: String) -> Bool {
        guard let slots else { return false }
        let element = element(id: id).map { pageSlot($0) ?? $0 }
        slots.adopt(control, forElementId: id, element)
        guard let element else { return false }
        regain(element)
        guard committed else { return false }
        updateNow()
        return slots.host(of: element) === control.mountHost
    }
}

extension LoomParabola {
    static func hold(_ layer: SimpleLayer, on flight: OverlayEffectPlan.Flight, for duration: Double, in container: SimpleLayer) {
        animate(layer, from: flight.from, to: flight.to, duration: duration, elevation: flight.elevation, peak: flight.scale, removeOnCompletion: false)
    }

    static func finishOverlay(_ overlay: LoomPresentationHost?, completed: Bool, completion: ((Bool) -> Void)?) {
        completion?(completed)
        overlay?.removeFromSuperview()
    }

    public static func animate(_ flying: SimpleLayer, from: CGPoint, to: CGPoint, duration: Double, elevation: CGFloat = 50,
                               peak: Double = 2, removeOnCompletion: Bool = true, completion: ((Bool) -> Void)? = nil) {
        let flight = OverlayEffectPlan.Flight(from: from, to: to, elevation: elevation, scale: peak), rest = flying.position
        let times = ((0 ... 9).map { Double($0) / 9 } + [0.5]).sorted(), poses = times.map(flight.pose)
        var frames = LoomKeyframes(values: ["x": poses.map { Double($0.center.x - rest.x) }, "y": poses.map { Double($0.center.y - rest.y) }, "scale": poses.map { Double($0.scale) }], times: times, duration: duration)
        frames.since = LoomHostMotion.now()
        flying.play(frames, LoomKeyframeMirrorOptions(maximumDuration: duration, maximumRepeats: 0, holdsLastFrame: !removeOnCompletion, completesWhenCut: true), completion: completion)
    }
}
#endif
