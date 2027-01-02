import Foundation
import LoomCore
import LoomCoreAnimationCA

extension LoomRowPins {
    func apply(_ move: LoomPinLayers.Movement, to layer: CALayer) {
        let key = "loom.rowPin.hop"
        for name in layer.animationKeys() ?? [] where name.hasPrefix("loom.rowPin.") || name == "position" || name == "position.y" {
            layer.removeAnimation(forKey: name)
        }
        if let hop = move.hop {
            let animation = LoomRowMotion.slide(from: CGPoint(x: 0, y: hop.distance), duration: hop.duration, timing: hop.timing.function)
            layer.add(animation, forKey: key)
        }
        if let transition, move.shared || !move.release.isEmpty {
            let key: String
            if move.shared, let slide = rowSlide {
                key = LoomRowMotion.positionKey
                layer.add(slide.animation, forKey: key)
            } else {
                key = nextMotionKey()
                layer.removeAnimation(forKey: LoomRowMotion.positionKey)
                let animation = LoomRowMotion.verticalKeyframes(values: move.release.map { NSValue(point: CGPoint(x: 0, y: $0.value)) },
                                                                keyTimes: move.release.map { NSNumber(value: $0.time) }, duration: transition.duration)
                if move.begin != 0 { animation.beginTime = layer.convertTime(CACurrentMediaTime(), from: nil) + move.begin }
                animation.timingFunction = transition.timing
                layer.add(animation, forKey: key)
            }
            if changes.departing, releaseTrack == nil { releaseTrack = (layer, key) }
        }
    }
}
