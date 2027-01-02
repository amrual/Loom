import AppKit
import Foundation
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

public enum LoomLayerConceal {
    public static func hide(_ layers: [CALayer], key: String, safety: CFTimeInterval? = nil) {
        guard !layers.isEmpty else { return }
        let hide = CABasicAnimation("opacity", from: 0, to: 0)
        if let safety {
            hide.duration = safety
            hide.timingFunction = CAMediaTimingFunction(name: .linear)
            hide.fillMode = .removed
        } else {
            hide.duration = 1
            hide.isRemovedOnCompletion = false
            hide.fillMode = .both
        }
        for layer in layers { layer.add(hide, forKey: key) }
    }

    public static func show(_ layers: [CALayer], key: String) {
        for layer in layers { layer.removeAnimation(forKey: key) }
    }
}

extension LoomPageView {
    public static var viewportSlidePrefix: String { "loom.viewportSlide." }

    public func slideViewport(by offset: CGFloat, duration: Double, timing: CAMediaTimingFunction) {
        guard offset != 0, let layer else { return }
        let start = CACurrentMediaTime()
        let animation = LoomRowMotion.slide(from: CGPoint(x: 0, y: offset), duration: duration, timing: timing)
        animation.beginTime = layer.convertTime(start, from: nil)
        layer.add(animation, forKey: Self.viewportSlidePrefix + String(start))
    }
}

public enum LoomLayerProperty: String {
    case position, bounds, transform, sublayerTransform, opacity, backgroundColor, cornerRadius
}

public extension LoomCurve {
    static func update(_ layer: CALayer, properties: [LoomLayerProperty], curve: LoomCurve?, changes: () -> Void) {
        update([(layer, properties)], curve: curve, changes: changes)
    }

    internal static func update(_ layers: [(CALayer, [LoomLayerProperty])], curve: LoomCurve?, changes: () -> Void) {
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        guard let curve, curve.duration > 0, curve.duration.isFinite else {
            changes()
            for (layer, properties) in layers {
                for property in properties { layer.removeAnimation(forKey: property.rawValue) }
            }
            return
        }
        var values: [(CALayer, String, NSObject?, NSObject?)] = []
        for (layer, properties) in layers {
            let shown = layer.presentation() ?? layer
            for property in properties {
                let key = property.rawValue
                let model = layer.value(forKey: key) as? NSObject
                values.append((layer, key, model, shown === layer ? model : shown.value(forKey: key) as? NSObject))
            }
        }
        changes()
        for (layer, key, model, from) in values {
            let to = layer.value(forKey: key) as? NSObject
            guard model != to else { continue }
            guard from != to else { layer.removeAnimation(forKey: key); continue }
            layer.add(curve.animation(keyPath: key, from: from, to: to), forKey: key)
        }
    }

    static func place(_ layer: CALayer, in frame: CGRect, curve: LoomCurve?) {
        update(layer, properties: [.position, .bounds], curve: curve) { layer.frame = frame }
    }
}
