import LoomCore
import LoomCoreAnimation
import LoomGeometry
import QuartzCore

public final class LoomAnimationCompletion: NSObject, CAAnimationDelegate {
    private var completion: ((Bool) -> Void)?

    public init(_ completion: @escaping (Bool) -> Void) { self.completion = completion }

    public func animationDidStop(_ anim: CAAnimation, finished flag: Bool) {
        let done = completion
        completion = nil
        done?(flag)
    }
}

public extension CABasicAnimation {
    convenience init(_ keyPath: String, from: Any? = nil, to: Any? = nil, seconds: Double = 0, curve: CAMediaTimingFunction? = nil) {
        self.init(keyPath: keyPath)
        (fromValue, toValue, duration, timingFunction) = (from, to, seconds, curve)
    }
}

public extension CASpringAnimation {
    convenience init(_ keyPath: String, mass: CGFloat, stiffness: CGFloat, damping: CGFloat, from: Any? = nil, to: Any? = nil, seconds: Double? = nil, playedIn: Double? = nil) {
        self.init(keyPath, from: from, to: to, curve: .init(name: .linear))
        (self.mass, self.stiffness, self.damping) = (mass, stiffness, damping)
        duration = seconds ?? settlingDuration
        if let playedIn { speed = Float(duration / playedIn) }
    }

    static func slide(_ keyPath: String, from: Any?, to: Any?, playedIn: Double? = nil) -> CASpringAnimation {
        .init(keyPath, mass: LoomSlideMotion.mass, stiffness: LoomSlideMotion.stiffness, damping: LoomSlideMotion.damping, from: from, to: to, seconds: LoomSlideMotion.springDuration, playedIn: playedIn)
    }
}

public extension CAKeyframeAnimation {
    convenience init(_ keyPath: String, values: [Any]?, times: [NSNumber]? = nil, seconds: Double = 0, mode: CAAnimationCalculationMode = .linear, curve: CAMediaTimingFunction? = nil) {
        self.init(keyPath: keyPath)
        (self.values, keyTimes, duration, calculationMode, timingFunction) = (values, times, seconds, mode, curve)
    }
}

public extension LoomTiming {
    private static let functions = LoomAnimationTiming.presetPoints.map {
        CAMediaTimingFunction(controlPoints: Float($0.0), Float($0.1), Float($0.2), Float($0.3))
    }

    var function: CAMediaTimingFunction {
        switch self {
        case let .named(name):
            return Self.functions[Int(LoomAnimationTiming.presetIndex(name))]
        case let .bezier(a, b, c, d):
            return CAMediaTimingFunction(controlPoints: Float(a), Float(b), Float(c), Float(d))
        }
    }
}

extension LoomCurve {
    public func timingFunction(_ name: String) -> CAMediaTimingFunction { LoomTiming.named(name).function }

    public static func timingFunction(_ t: LoomTiming) -> CAMediaTimingFunction { t.function }

    public func animation(keyPath: String, from: Any?, to: Any? = nil, additive: Bool = false) -> CAAnimation {
        let a: CABasicAnimation
        switch kind {
        case let .spring(mass, stiffness, damping, springDuration):
            a = CASpringAnimation(keyPath, mass: mass, stiffness: stiffness, damping: damping, seconds: springDuration > 0 ? springDuration : nil, playedIn: springDuration > 0 ? duration : nil)
        case let .timing(name):
            a = CABasicAnimation(keyPath, seconds: duration, curve: LoomTiming.named(name).function)
        case let .bezier(x1, y1, x2, y2):
            a = CABasicAnimation(keyPath, seconds: duration, curve: LoomTiming.bezier(x1, y1, x2, y2).function)
        }
        a.fromValue = from
        if let to = to { a.toValue = to }
        if additive { a.isAdditive = true }
        guard delay > 0 else { return a }
        let total = delay + a.duration / Double(a.speed)
        a.fillMode = .backwards
        guard total.isFinite, total < 86_400 else {
            a.beginTime = CACurrentMediaTime() + delay
            return a
        }
        a.beginTime = delay
        let group = CAAnimationGroup()
        group.animations = [a]
        group.duration = total
        return group
    }
}

public extension CATransform3D {
    init(_ t: LoomTransform3D) {
        self.init(m11: t.m11, m12: t.m12, m13: t.m13, m14: t.m14, m21: t.m21, m22: t.m22, m23: t.m23, m24: t.m24,
                  m31: t.m31, m32: t.m32, m33: t.m33, m34: t.m34, m41: t.m41, m42: t.m42, m43: t.m43, m44: t.m44)
    }

    init?(loom v: Value) {
        guard let transform = LoomTransform3D(loom: v) else { return nil }
        self.init(transform)
    }
}

extension LoomRowMotion {
    package static func installVerticalKeyframes(on object: AnyObject?, values: [CGFloat], progress: [CGFloat], duration: Double, timing: CAMediaTimingFunction, key: @autoclosure () -> String) {
        guard let layer = object as? CALayer else { return }
        let start = min(0, progress.first ?? 0)
        let animation = verticalKeyframes(values: values.map { NSValue(point: CGPoint(x: 0, y: $0)) },
                                          keyTimes: progress.map { NSNumber(value: Double($0 - start)) }, duration: duration)
        if start < 0 { animation.beginTime = layer.convertTime(CACurrentMediaTime(), from: nil) + Double(start) * duration }
        animation.timingFunction = timing
        layer.add(animation, forKey: key())
    }

    package static func verticalFlight<Result>(on layer: CALayer, key: String, sample: (CGFloat, TimeInterval, (TimeInterval) -> Double) -> Result) -> Result? {
        guard let animation = layer.animation(forKey: key) as? CABasicAnimation,
              let from = (animation.fromValue as? NSValue)?.pointValue.y else { return nil }
        return sample(from, animation.beginTime) { LoomResidualCurve.progress(animation, elapsed: $0) }
    }
}

public typealias LoomPluginLayer = CALayer
public typealias LoomPluginTransform = CATransform3D

public enum LoomPluginLayerPose {
    public static let identity: CATransform3D = CATransform3DIdentity

    public static func scale(x: CGFloat, y: CGFloat, movedBy offset: CGPoint = .zero) -> CATransform3D {
        CATransform3DConcat(CATransform3DMakeScale(x, y, 1), CATransform3DMakeTranslation(offset.x, offset.y, 0))
    }

    public static func isIdentity(_ transform: CATransform3D) -> Bool {
        CATransform3DIsIdentity(transform)
    }

    public static func apply(_ transform: CATransform3D, to object: AnyObject?) {
        guard let layer = object as? CALayer else { return }
        if !CATransform3DEqualToTransform(layer.transform, transform) {
            layer.transform = transform
        }
    }
}

public extension LoomTransform3D {
    init(_ t: CATransform3D) {
        self.init(m11: t.m11, m12: t.m12, m13: t.m13, m14: t.m14, m21: t.m21, m22: t.m22, m23: t.m23, m24: t.m24,
                  m31: t.m31, m32: t.m32, m33: t.m33, m34: t.m34, m41: t.m41, m42: t.m42, m43: t.m43, m44: t.m44)
    }
}

package enum LoomCubeTurn {
    package static let key = LoomCubeTurnPlan.key
    package static let fadeKey = LoomCubeTurnPlan.fadeKey
    package static let duration = LoomCubeTurnPlan.duration

    package static func place(_ layer: CALayer, transform: LoomTransform3D, opacity: Float) {
        let transform = CATransform3D(transform)
        LoomLayerTransaction.still {
            if !CATransform3DEqualToTransform(layer.transform, transform) { layer.transform = transform }
            if layer.opacity != opacity { layer.opacity = opacity }
        }
    }

    package static func settle(_ layer: CALayer, from: CGFloat, to: CGFloat, fade: (from: Float, to: Float), pose: (CGFloat) -> LoomTransform3D) {
        layer.add(turn(from: from, to: to, pose: pose), forKey: key)
        if fade.from != fade.to {
            layer.add(LoomCurve.timed(.named("easeOut"), duration: duration, delay: 0).animation(keyPath: "opacity", from: fade.from, to: fade.to), forKey: fadeKey)
        } else {
            layer.removeAnimation(forKey: fadeKey)
        }
    }

    package static func cancel(_ layer: CALayer) {
        layer.removeAnimation(forKey: key)
        layer.removeAnimation(forKey: fadeKey)
    }

    package static func end(_ layer: CALayer) {
        LoomLayerTransaction.still {
            cancel(layer)
            layer.transform = CATransform3DIdentity
            layer.opacity = 1
        }
    }

    private static func turn(from: CGFloat, to: CGFloat, pose: (CGFloat) -> LoomTransform3D) -> CAKeyframeAnimation {
        let turn = CAKeyframeAnimation(keyPath: "transform")
        turn.values = LoomCubeTurnPlan.frames(from: from, to: to) { progress in
            NSValue(caTransform3D: CATransform3D(pose(progress)))
        }
        turn.keyTimes = LoomCubeTurnPlan.keyTimes.map { NSNumber(value: $0) }
        turn.calculationMode = .discrete
        turn.duration = duration
        return turn
    }
}

public extension LoomRevealMotion {
    static func flash(frame: CGRect, color: CGColor?, delay: Double, in host: CALayer) -> CALayer {
        let flash = CALayer()
        flash.actions = ["position": NSNull(), "bounds": NSNull(), "opacity": NSNull(), "backgroundColor": NSNull()]
        flash.frame = frame
        flash.backgroundColor = color
        flash.opacity = 0
        flash.zPosition = 999
        flash.name = flashName
        host.addSublayer(flash)
        let a = CASpringAnimation.slide("opacity", from: 0, to: flashOpacity)
        a.autoreverses = true
        a.fillMode = .forwards
        if delay > 0 {
            a.beginTime = flash.convertTime(CACurrentMediaTime(), from: nil) + delay
            a.fillMode = .both
        }
        a.delegate = LoomAnimationCompletion { [weak flash] _ in flash?.removeFromSuperlayer() }
        flash.add(a, forKey: "opacity")
        return flash
    }

    static func pulse(_ layer: CALayer, since: TimeInterval) {
        let a = CASpringAnimation.slide("opacity", from: layer.presentation()?.opacity ?? layer.opacity, to: flashOpacity)
        a.autoreverses = true
        a.beginTime = layer.convertTime(since, from: nil)
        layer.add(a, forKey: flashName)
    }
}
