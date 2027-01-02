import Foundation
import LoomCore
import LoomCoreAnimation

package final class LoomNativeFollow {
    private let values = NSMapTable<AnyObject, NSNumber>(keyOptions: .weakMemory, valueOptions: .strongMemory)
    private let tracked = NSHashTable<CALayer>.weakObjects()

    package init() {}

    package func followFade(of place: CALayer?, below roots: [CALayer?], on view: LoomHost) {
        guard let target = view.hostLayer else { return }
        var parent = place?.superlayer, levels = LoomFollowedLevels(), fade: (CALayer, CAAnimation)?
        while let layer = parent, !roots.contains(where: { $0 === layer }) {
            let track = layer.animation(forKey: "opacity").flatMap { $0.repeatCount <= 1 ? $0 : nil }
            if levels.add(layer.opacity, moves: track != nil), let track { fade = (layer, track) }
            parent = layer.superlayer
        }
        guard let (source, track) = fade, target.animation(forKey: LoomNativeMotion.appearKeys[2]) == nil else { return release(target) }
        apply(levels.rest, to: view)
        guard let animation = Self.opacityMirror(track, from: source, to: target, factor: levels.still) else { return release(target) }
        let key = Self.keyPrefix + "opacity.\(levels.still)"
        tracked.add(target)
        for old in target.animationKeys() ?? [] where old.hasPrefix(Self.keyPrefix) && old != key {
            target.removeAnimation(forKey: old)
        }
        if target.animation(forKey: key) == nil { target.add(animation, forKey: key) }
    }

    package func release(_ layer: CALayer) {
        guard tracked.contains(layer) else { return }
        tracked.remove(layer)
        for key in layer.animationKeys() ?? [] where key.hasPrefix(Self.keyPrefix) {
            layer.removeAnimation(forKey: key)
        }
    }

    package func apply(_ value: Float, to view: LoomHost) {
        guard let layer = view.hostLayer else { return }
        var previous = values.object(forKey: view)?.floatValue
        if let next = LoomOpacityFollow.next(value, shown: layer.opacity, held: &previous) {
            LoomLayerTransaction.begin(animated: false)
            layer.opacity = next
            LoomLayerTransaction.commit()
        }
        if let previous { values.setObject(NSNumber(value: previous), forKey: view) } else { values.removeObject(forKey: view) }
    }

    package func reset(_ view: LoomHost) {
        guard values.object(forKey: view) != nil else { return }
        apply(1, to: view)
        values.removeObject(forKey: view)
    }

    package static let keyPrefix = "loom.follow."
    package static let clipMaskName = "loom.clip"
    private static let lateAge: CFTimeInterval = 0.02

    private static func opacityMirror(_ animation: CAAnimation, from source: CALayer, to target: CALayer, factor: Float) -> CAAnimation? {
        guard source.superlayer != nil else { return nil }
        let start = CACurrentMediaTime()
        if let group = animation as? CAAnimationGroup {
            for child in (group.animations ?? []).reversed() {
                guard let converted = opacity(child, source: source, factor: factor),
                      let wrapper = group.copy() as? CAAnimationGroup else { continue }
                wrapper.animations = [converted]
                return retimed(wrapper, original: group, source: source, target: target, stamp: start)
            }
            return nil
        }
        guard let converted = opacity(animation, source: source, factor: factor) else { return nil }
        return retimed(converted, original: animation, source: source, target: target, stamp: start)
    }

    private static func retimed(_ converted: CAAnimation, original: CAAnimation, source: CALayer, target: CALayer, stamp: CFTimeInterval) -> CAAnimation {
        converted.delegate = nil
        if original.beginTime != 0 {
            converted.beginTime = target.convertTime(source.convertTime(original.beginTime, to: nil), from: nil)
        } else if CACurrentMediaTime() - stamp > lateAge {
            converted.beginTime = target.convertTime(stamp, from: nil)
        }
        return converted
    }

    private static func number(_ value: Any?) -> Double? { (value as? NSNumber)?.doubleValue }

    private static func opacity(_ animation: CAAnimation, source: CALayer, factor: Float) -> CAAnimation? {
        guard let property = animation as? CAPropertyAnimation, property.keyPath == "opacity",
              let copy = property.copy() as? CAPropertyAnimation else { return nil }
        if let basic = copy as? CABasicAnimation {
            guard let from = number(basic.fromValue) else { return nil }
            basic.fromValue = NSNumber(value: Float(from) * factor)
            basic.toValue = NSNumber(value: Float(number(basic.toValue) ?? Double(source.opacity)) * factor)
            basic.byValue = nil
        } else if let keyframes = copy as? CAKeyframeAnimation {
            keyframes.values = keyframes.values?.map { NSNumber(value: Float(number($0) ?? 1) * factor) }
        } else {
            return nil
        }
        return copy
    }
}
