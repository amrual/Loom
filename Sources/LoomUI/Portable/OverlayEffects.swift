import Foundation
import LoomCore
@_exported import enum LoomCore.LoomParabola

public protocol LoomOverlayEffect: AnyObject {
    var layer: LoomPlatformLayer { get }
    func play(finished: @escaping () -> Void)
}

public typealias LoomOverlayEffectFactory = (_ name: String, _ size: CGSize) -> LoomOverlayEffect?

package protocol LoomEffectSurface {
    func refreshEffectFactory()
}

final class LoomOverlayEffects {
    private let container = LoomOverlayLayer()
    private var running: [ObjectIdentifier: (effect: LoomOverlayEffect, layer: LoomPlatformLayer, finish: () -> Void)] = [:]

    init(over host: LoomPlatformLayer) {
        container.anchorPoint = .zero
        container.zPosition = 10_000
        container.masksToBounds = false
        host.addSublayer(container)
    }

    var count: Int { running.count }

    static func then(_ options: Value) -> String? {
        guard case let .record(fields) = options, let name = fields["then"]?.asString, !name.isEmpty else { return nil }
        return name
    }

    func add(_ effect: LoomOverlayEffect, _ plan: OverlayEffectPlan, in bounds: CGRect, finish: @escaping () -> Void) -> ObjectIdentifier {
        container.frame = bounds
        let layer = effect.layer, key = ObjectIdentifier(layer)
        running[key] = (effect, layer, finish)
        let place = {
            layer.frame = plan.frame
            self.container.addSublayer(layer)
        }
        guard let flight = plan.flight else {
            place()
            return key
        }
        LoomLayerTransaction.still {
            place()
            LoomParabola.hold(layer, on: flight, for: plan.duration, in: container)
        }
        return key
    }

    func remove(_ key: ObjectIdentifier) {
        guard let entry = running.removeValue(forKey: key) else { return }
        entry.layer.removeAllAnimations()
        entry.layer.removeFromSuperlayer()
        entry.finish()
    }
}

protocol LoomOverlayEffectHost: LoomPageView {
    var trust: LoomTrust { get }
    var overlayState: LoomOverlayEffects? { get set }
    var effectsHost: LoomPlatformLayer? { get }
    var isRightToLeftLayout: Bool { get }
    func finishOverlay(after duration: Double, _ work: @escaping () -> Void)
}

#if LOOM_PORTABLE
extension LoomView: LoomOverlayEffectHost {}
#endif

extension LoomOverlayEffects {
    static let installed: Void = {
        LoomStandardLibrary.pluginActions["effects.play"] = { args, call in
            guard let view = call.origin as? any LoomOverlayEffectHost, args.count >= 2, let name = args[0].asString, let at = args[1].asString else { return }
            view.playOverlayEffect(name, at: at, options: args.count > 2 ? args[2] : .null, call: call)
        }
        LoomStandardLibrary.pluginActions["effects.fly"] = { args, call in
            guard let view = call.origin as? any LoomOverlayEffectHost, args.count >= 3, let to = args[2].asString else { return }
            view.flyOverlayEffect(args[0].asString ?? "", from: args[1], to: to, options: args.count > 3 ? args[3] : .null, call: call)
        }
    }()
}

extension LoomOverlayEffectHost {
    func finishOverlay(after duration: Double, _ work: @escaping () -> Void) {
        DispatchQueue.main.asyncAfter(deadline: .now() + duration, execute: work)
    }

    private var overlayLayer: LoomOverlayEffects? {
        if let overlayState { return overlayState }
        guard let host = effectsHost else { return nil }
        let made = LoomOverlayEffects(over: host)
        overlayState = made
        return made
    }

    var overlayEffectCount: Int { overlayState?.count ?? 0 }

    private static func handler(_ options: Value, call: LoomCall) -> () -> Void {
        guard let then = LoomOverlayEffects.then(options) else { return {} }
        let send = call.send
        return { send(then, []) }
    }

    private func runOverlayEffect(_ name: String, _ plan: OverlayEffectPlan, then: @escaping () -> Void) -> Bool {
        guard let host = layer, let overlay = overlayLayer, overlay.count < OverlayEffectPlan.limit(for: trust), let effect = overlayEffects?(name, plan.frame.size) else { return false }
        let key = overlay.add(effect, plan, in: host.bounds, finish: then)
        effect.play { [weak overlay] in
            if plan.flight == nil { DispatchQueue.main.async { overlay?.remove(key) } }
        }
        finishOverlay(after: plan.duration) { [weak overlay] in overlay?.remove(key) }
        return true
    }

    func playOverlayEffect(_ name: String, at id: String, options: Value, call: LoomCall) {
        let then = Self.handler(options, call: call)
        updateNow()
        guard let plan = OverlayEffectPlan(presentedPage?.observe([.string("effectPlay"), .string(id), options, .bool(isRightToLeftLayout)])),
              runOverlayEffect(name, plan, then: then) else { then(); return }
    }

    func flyOverlayEffect(_ name: String, from: Value, to id: String, options: Value, call: LoomCall) {
        let then = Self.handler(options, call: call)
        updateNow()
        guard !(LoomStandardLibrary.reduceMotionOverride ?? LoomPlatformView.input.reducesMotion),
              let plan = OverlayEffectPlan(presentedPage?.observe([.string("effectFly"), from, .string(id), options])), runOverlayEffect(name, plan, then: then) else { then(); return }
    }
}

public extension LoomParabola {
    @discardableResult
    static func animate(_ layer: LoomPlatformLayer, fromPoint: CGPoint, toPoint: CGPoint, in window: LoomHostWindow, completion: ((Bool) -> Void)? = nil, duration: Double = 0.2) -> LoomPresentationHost {
        let overlay = LoomPresentationHost(frame: CGRect(origin: .zero, size: window.frame.size))
        (window as? LoomPlatformWindow)?.contentView?.addSubview(overlay)
        let from = overlay.convert(fromPoint, from: nil)
        let to = overlay.convert(toPoint, from: nil)
        layer.removeFromSuperlayer()
        layer.frame.origin = CGPoint(x: to.x - layer.frame.width / 2, y: to.y - layer.frame.height / 2)
        overlay.layer?.addSublayer(layer)
        animate(layer, from: from, to: to, duration: duration) { [weak overlay] completed in
            finishOverlay(overlay, completed: completed, completion: completion)
        }
        return overlay
    }
}
