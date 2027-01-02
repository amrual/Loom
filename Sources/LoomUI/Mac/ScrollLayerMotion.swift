import Foundation
import LoomCore
import LoomCoreAnimation
import LoomCoreAnimationCA

extension LoomRowPins {
    private static let hopTiming = LoomCurve.timingFunction(LoomTiming.bezier(0.5, 1.0 + 0.4 / 3.0, 1, 1))

    func apply(_ move: LoomPinLayers.Movement, to layer: CALayer) {
        let key = "loom.rowPin.hop"
        for name in layer.animationKeys() ?? [] where name.hasPrefix("loom.rowPin.") || name == "position" || name == "position.y" {
            layer.removeAnimation(forKey: name)
        }
        if let hop = move.hop {
            let animation = LoomRowMotion.slide(from: CGPoint(x: 0, y: hop.distance), duration: hop.duration, timing: Self.hopTiming)
            layer.add(animation, forKey: key)
        }
        if let first = move.release.first, let transition {
            let key: String
            if let slide = rowSlide, move.release.count == 2, first.time == 0, abs(first.value - slide.distance) < 0.01 {
                key = LoomRowMotion.positionKey
                layer.add(slide.animation, forKey: key)
            } else {
                key = nextMotionKey()
                layer.removeAnimation(forKey: LoomRowMotion.positionKey)
                let start = min(0, first.time)
                let animation = LoomRowMotion.verticalKeyframes(values: move.release.map { NSValue(point: CGPoint(x: 0, y: $0.value)) },
                                                                keyTimes: move.release.map { NSNumber(value: $0.time - start) }, duration: transition.duration)
                if start < 0 { animation.beginTime = layer.convertTime(CACurrentMediaTime(), from: nil) + start * transition.duration }
                animation.timingFunction = transition.timing
                layer.add(animation, forKey: key)
            }
            if changes.departing, releaseTrack == nil { releaseTrack = (layer, key) }
        }
    }
}
