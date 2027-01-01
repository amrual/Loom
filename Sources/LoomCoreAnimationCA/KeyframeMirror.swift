import Foundation
import LoomCore

public extension CALayer {
    func stopLoomMotion() {
        for key in animationKeys() ?? [] where key.hasPrefix(LoomKeyframeMirrorSampling.keyPrefix) { removeAnimation(forKey: key) }
    }
}

extension CAMediaTimingFillMode {
    init(before: Bool, after: Bool) { self = before ? after ? .both : .backwards : after ? .forwards : .removed }
}

public enum LoomKeyframeMirroring {
    public static func remove(from layer: CALayer) {
        layer.stopLoomMotion()
        if layer.mask?.name == LoomKeyframeMirrorSampling.maskName { layer.mask = nil }
    }

    public static func hasBlurFilter(_ layer: CALayer) -> Bool {
        layer.filters?.contains { ($0 as? NSObject)?.value(forKey: "name") as? String == "gaussianBlur" } == true
    }

    public static func apply(_ k: LoomKeyframes, to layer: CALayer, flippedParent flippedSuperview: Bool, flipped: Bool, _ options: LoomKeyframeMirrorOptions, completion: (() -> Void)?) {
        remove(from: layer)
        let plan = LoomKeyframeMirrorPlan(k, flippedSuperview: flippedSuperview, modelOpacity: Double(layer.opacity), options)
        var end = completion.map { done in
            LoomAnimationCompletion { finished in
                if finished || options.completesWhenCut { done() }
            }
        }
        func make(_ path: String, _ values: [Any], additive: Bool, track: String?, times: [Double]?) -> CAAnimation {
            let a = CAKeyframeAnimation(path, values: values, times: times?.map { NSNumber(value: $0) }, seconds: plan.frames.duration)
            let timings = k.timings(for: track)
            a.timingFunctions = (0..<max(1, values.count - 1)).map { timings[min($0, timings.count - 1)].function }
            a.isAdditive = additive
            a.repeatCount = plan.frames.repeatCount
            a.autoreverses = plan.frames.autoreverse
            a.isRemovedOnCompletion = plan.frames.repeatCount != .infinity && !options.holdsLastFrame
            a.fillMode = CAMediaTimingFillMode(before: plan.begin != nil, after: options.holdsLastFrame)
            if let begin = plan.begin { a.beginTime = layer.convertTime(begin.since ?? CACurrentMediaTime(), from: nil) + begin.delay }
            if let delegate = end {
                a.delegate = delegate
                end = nil
            }
            return a
        }
        for track in plan.tracks {
            if track.property == .blur, !hasBlurFilter(layer) { layer.filters = (layer.filters ?? []) + [LoomBlur.make(0)] }
            let path = track.property == .blur ? LoomBlur.keyPath : track.property.rawValue
            layer.add(make(path, values(track.samples, on: layer), additive: false, track: track.curveTrack, times: track.times), forKey: track.property.key)
        }
        if k.hasMask {
            let down = layer.superlayer.map { layer.convert(CGPoint(x: 0, y: 1), to: $0).y - layer.convert(CGPoint.zero, to: $0).y } ?? (flipped == flippedSuperview ? 1 : -1)
            let maskYSign = LoomKeyframeMirrorSampling.maskYSign(flippedSuperview: flippedSuperview, down: Double(down))
            LoomKeyframeMaskPlan(k, bounds: layer.bounds, ySign: maskYSign)?.apply(to: layer) { path, values, additive, track in
                make(path, values, additive: additive, track: track, times: k.times(for: values.count))
            }
        }
        if let end {
            DispatchQueue.main.async { end.animationDidStop(CAAnimation(), finished: true) }
        }
    }

    private static func values(_ samples: LoomKeyframeMirrorPlan.Samples, on layer: CALayer) -> [Any] {
        switch samples {
        case let .numbers(values): return values.map { NSNumber(value: $0) }
        case let .transforms(poses):
            let size = layer.bounds.size
            let center = CGPoint(x: size.width * (0.5 - layer.anchorPoint.x), y: size.height * (0.5 - layer.anchorPoint.y))
            return poses.map { pose in
                var t = CATransform3DMakeTranslation(center.x + CGFloat(pose.x), center.y + CGFloat(pose.y), 0)
                if pose.angleRadians != 0 { t = CATransform3DRotate(t, CGFloat(pose.angleRadians), 0, 0, 1) }
                t = CATransform3DScale(t, CGFloat(pose.scaleX), CGFloat(pose.scaleY), 1)
                t = CATransform3DTranslate(t, -center.x, -center.y, 0)
                return NSValue(caTransform3D: CATransform3DConcat(t, layer.transform))
            }
        }
    }
}

private extension LoomKeyframeMaskPlan {
    func apply(to layer: CALayer, make: (String, [Any], Bool, String) -> CAAnimation) {
        guard layer.mask == nil || layer.mask?.name == LoomKeyframeMirrorSampling.maskName else { return }
        let mask = layer.mask ?? CALayer()
        let black = CGColor(gray: 0, alpha: 1)
        mask.name = LoomKeyframeMirrorSampling.maskName
        mask.actions = ["position": NSNull(), "bounds": NSNull(), "backgroundColor": NSNull(), "cornerRadius": NSNull(), "onOrderIn": NSNull(), "onOrderOut": NSNull()]
        if #available(macOS 10.15, *) { mask.cornerCurve = isContinuous(on: layer.cornerCurve == .continuous) ? .continuous : .circular }
        mask.backgroundColor = inverted ? nil : black
        mask.borderColor = inverted ? black : nil
        mask.borderWidth = CGFloat(ring)
        mask.bounds = bounds
        mask.position = position
        mask.cornerRadius = CGFloat(radius)
        if layer.mask !== mask { layer.mask = mask }
        for track in tracks {
            mask.add(make(track.path, track.values.map { NSNumber(value: $0) }, track.additive, track.name), forKey: LoomKeyframeMirrorSampling.keyPrefix + track.name)
        }
    }
}

extension CALayer: LoomKeyframeTarget {
    public func applyKeyframes(_ k: LoomKeyframes, _ options: LoomKeyframeMirrorOptions, completion: (() -> Void)?) {
        LoomKeyframeMirroring.apply(k, to: self, flippedParent: options.flipped, flipped: options.flipped, options, completion: completion)
    }

    public func removeKeyframes() { LoomKeyframeMirroring.remove(from: self) }
}
