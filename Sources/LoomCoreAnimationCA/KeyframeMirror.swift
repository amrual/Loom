import CLoomBridge
import LoomBridge
import Foundation
import LoomCore

public extension CALayer {
    func stopLoomMotion() {
        for key in animationKeys() ?? [] where key.hasPrefix(LoomKeyframeMirroring.keyPrefix) { removeAnimation(forKey: key) }
    }
}

extension CAMediaTimingFillMode {
    init(before: Bool, after: Bool) { self = before ? after ? .both : .backwards : after ? .forwards : .removed }
}

public enum LoomKeyframeMirroring {
    fileprivate static let keyPrefix = "loom.mirror."

    public static func remove(from layer: CALayer) {
        layer.stopLoomMotion()
        if layer.mask?.name == LoomKeyframeMask.layerName { layer.mask = nil }
    }

    public static func hasBlurFilter(_ layer: CALayer) -> Bool {
        layer.filters?.contains { ($0 as? NSObject)?.value(forKey: "name") as? String == "gaussianBlur" } == true
    }

    public static func apply(_ k: LoomKeyframes, to layer: CALayer, flippedParent flippedSuperview: Bool, flipped: Bool, _ options: LoomKeyframeMirrorOptions, completion: (() -> Void)?) {
        remove(from: layer)
        var end = completion.map { done in
            LoomAnimationCompletion { finished in
                if finished || options.completesWhenCut { done() }
            }
        }
        let t = layer.transform
        let pose = LoomLayerPose(model: (t.m11, t.m12, t.m13, t.m14, t.m21, t.m22, t.m23, t.m24,
                                         t.m31, t.m32, t.m33, t.m34, t.m41, t.m42, t.m43, t.m44),
                                 width: layer.bounds.width, height: layer.bounds.height, anchorX: layer.anchorPoint.x, anchorY: layer.anchorPoint.y,
                                 pivotX: 0, pivotY: 0, opacity: Double(layer.opacity), flipped: flippedSuperview, pivot: false, leaves: false)
        let x = k.values["x"], y = k.values["y"], scale = k.values["scale"]
        let sx = k.values["scaleX"], sy = k.values["scaleY"], rotation = k.values["rotation"]
        let opacity = k.values["opacity"], radius = k.values["cornerRadius"], blur = k.values["blur"]
        let times = k.times ?? []
        var down: CGFloat = flipped == flippedSuperview ? 1 : -1
        if k.hasMask, let parent = layer.superlayer {
            down = layer.convert(CGPoint(x: 0, y: 1), to: parent).y - layer.convert(CGPoint.zero, to: parent).y
        }
        var mirror = LoomLayerMirror(pose: pose, counts: (x?.count ?? -1, y?.count ?? -1, scale?.count ?? -1, sx?.count ?? -1,
                                              sy?.count ?? -1, rotation?.count ?? -1, opacity?.count ?? -1, radius?.count ?? -1, blur?.count ?? -1, times.count),
                                     duration: k.duration, delay: k.delay, repeats: Double(k.repeatCount), maxDuration: options.maximumDuration,
                                     maxRepeats: Double(options.maximumRepeats), maxBlur: options.maximumBlur, down: down,
                                     joins: k.since != nil, holds: options.holdsLastFrame, reverses: k.autoreverse)
        var buffer = [UInt8](repeating: 0, count: 4096)
        let reply = loom_host_keyframes(nil, 0, &buffer, buffer.count, &mirror, x ?? [], y ?? [], scale ?? [], sx ?? [], sy ?? [],
                                        rotation ?? [], opacity ?? [], radius ?? [], blur ?? [], times)
        defer {
            if let end { DispatchQueue.main.async { end.animationDidStop(CAAnimation(), finished: true) } }
        }
        guard reply.state == LOOM_BRIDGE_DONE, let bytes = reply.id == 0 ? buffer : try? reply.bytes() else { return }
        var reader = LoomRustReader(bytes, count: reply.length)
        guard let duration = reader.double(), let delay = reader.double(), let repeats = reader.double(), let sign = reader.double(),
              let flags = reader.byte(), let tracks = reader.items({ LoomLayerTrack(&$0, color: nil) }) else { return }
        func make(_ path: String, _ values: [Any], additive: Bool, track: String?, times: [Double]?) -> CAAnimation {
            let a = CAKeyframeAnimation(path, values: values, times: times?.map { NSNumber(value: $0) }, seconds: duration)
            let timings = k.timings(for: track)
            a.timingFunctions = (0..<max(1, values.count - 1)).map { timings[min($0, timings.count - 1)].function }
            a.isAdditive = additive
            a.repeatCount = Float(repeats)
            a.autoreverses = flags & 1 != 0
            a.isRemovedOnCompletion = flags & 8 == 0
            a.fillMode = CAMediaTimingFillMode(before: flags & 2 != 0, after: flags & 4 != 0)
            if flags & 2 != 0 { a.beginTime = layer.convertTime(k.since ?? CACurrentMediaTime(), from: nil) + delay }
            if let delegate = end {
                a.delegate = delegate
                end = nil
            }
            return a
        }
        for track in tracks {
            if track.path == "blur", !hasBlurFilter(layer) { layer.filters = (layer.filters ?? []) + [LoomBlur.make(0)] }
            let path = track.path == "blur" ? LoomBlur.keyPath : track.path
            let animation = make(path, track.values.map(LoomHostedKeyframes.object), additive: false,
                                 track: track.name.isEmpty ? nil : track.name, times: track.times.isEmpty ? nil : track.times)
            layer.add(animation, forKey: keyPrefix + track.path)
        }
        if k.hasMask {
            LoomKeyframeMaskPlan(k, bounds: layer.bounds, ySign: sign)?.apply(to: layer) { path, values, additive, track in
                make(path, values, additive: additive, track: track, times: k.times(for: values.count))
            }
        }
    }
}

private extension LoomKeyframeMaskPlan {
    func apply(to layer: CALayer, make: (String, [Any], Bool, String) -> CAAnimation) {
        guard layer.mask == nil || layer.mask?.name == LoomKeyframeMask.layerName else { return }
        let mask = layer.mask ?? CALayer()
        let black = CGColor(gray: 0, alpha: 1)
        mask.name = LoomKeyframeMask.layerName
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
            mask.add(make(track.path, track.values.map { NSNumber(value: $0) }, track.additive, track.name), forKey: LoomKeyframeMirroring.keyPrefix + track.name)
        }
    }
}

extension CALayer: LoomKeyframeTarget {
    public func applyKeyframes(_ k: LoomKeyframes, _ options: LoomKeyframeMirrorOptions, completion: (() -> Void)?) {
        LoomKeyframeMirroring.apply(k, to: self, flippedParent: options.flipped, flipped: options.flipped, options, completion: completion)
    }

    public func removeKeyframes() { LoomKeyframeMirroring.remove(from: self) }
}
