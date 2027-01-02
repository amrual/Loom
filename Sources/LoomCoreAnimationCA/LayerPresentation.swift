import CLoomBridge
import LoomCore
import LoomGeometry
import LoomCoreAnimation

public enum LoomLayerPresentation {
    public struct Geometry: Equatable {
        public var position: CGPoint
        public var bounds: CGRect
    }

    public static func geometry(of layer: CALayer, at time: CFTimeInterval = CACurrentMediaTime()) -> Geometry {
        geometry(of: layer, at: time, excluding: nil)
    }
    private static func geometry(of layer: CALayer, at time: CFTimeInterval, excluding ignored: String?) -> Geometry {
        guard let keys = layer.animationKeys(), !keys.isEmpty else { return Geometry(position: layer.position, bounds: layer.bounds) }
        let model = LoomLayerCoordinates(x: layer.position.x, y: layer.position.y, bounds: LoomControlRect(layer.bounds))
        var shown = model
        let local = layer.convertTime(time, from: nil)
        for key in keys where key != ignored {
            guard let animation = layer.animation(forKey: key) else { continue }
            apply(animation, parentTime: local, model: model, to: &shown)
        }
        return Geometry(position: CGPoint(x: shown.x, y: shown.y), bounds: shown.bounds.tokenRect)
    }

    public static var evaluatesAnimations = false
    static func owned(_ layer: CALayer) -> Double { layer.value(forKey: "loomOwned") as? Double ?? 0 }

    public static func shownBounds(of layer: CALayer, at time: CFTimeInterval = CACurrentMediaTime()) -> CGRect? {
        evaluatesAnimations ? geometry(of: layer, at: time).bounds : layer.presentation()?.bounds
    }

    public static func frame(of layer: CALayer, in root: CALayer, through stop: CALayer? = nil, excluding key: String? = nil, at time: CFTimeInterval = CACurrentMediaTime()) -> CGRect? {
        guard let superlayer = layer.superlayer else { return nil }
        let own = geometry(of: layer, at: time, excluding: key)
        var local = layer.frame
        local.origin.x += own.position.x - layer.position.x - layer.anchorPoint.x * (own.bounds.width - layer.bounds.width)
        local.origin.y += own.position.y - layer.position.y - layer.anchorPoint.y * (own.bounds.height - layer.bounds.height)
        local.size.width += own.bounds.width - layer.bounds.width
        local.size.height += own.bounds.height - layer.bounds.height
        var rect = root.convert(local, from: superlayer)
        var current = superlayer
        while current !== root, current !== stop, let parent = current.superlayer {
            let presented = geometry(of: current, at: time)
            let moved = CGPoint(x: presented.position.x - current.position.x, y: presented.position.y - current.position.y)
            let scrolled = CGPoint(x: current.bounds.minX - presented.bounds.minX, y: current.bounds.minY - presented.bounds.minY)
            if moved != .zero {
                let delta = vector(moved, from: parent, to: root)
                rect = rect.offsetBy(dx: delta.x, dy: delta.y)
            }
            if scrolled != .zero {
                let delta = vector(scrolled, from: current, to: root)
                rect = rect.offsetBy(dx: delta.x, dy: delta.y)
            }
            current = parent
        }
        return rect
    }

    private static func vector(_ v: CGPoint, from layer: CALayer, to root: CALayer) -> CGPoint {
        let a = root.convert(CGPoint.zero, from: layer)
        let b = root.convert(v, from: layer)
        return CGPoint(x: b.x - a.x, y: b.y - a.y)
    }

    fileprivate static func curve(_ function: CAMediaTimingFunction?) -> LoomParsedCurve {
        guard let function else { return LoomParsedCurve() }
        var first: [Float] = [0, 0], second: [Float] = [0, 0]
        function.getControlPoint(at: 1, values: &first)
        function.getControlPoint(at: 2, values: &second)
        return LoomParsedCurve(duration: 0, delay: 0, a: Double(first[0]), b: Double(first[1]), c: Double(second[0]), d: Double(second[1]), kind: 6)
    }

    private static func apply(_ animation: CAAnimation, parentTime: Double, inGroup: Bool = false, inherited: Double = 0.25, model: LoomLayerCoordinates, to shown: inout LoomLayerCoordinates) {
        var step = LoomLayerMoment()
        step.time = parentTime
        step.grouped = inGroup
        step.inherited = inherited
        step.begin = animation.beginTime
        step.duration = animation.duration
        step.speed = Double(animation.speed)
        step.offset = animation.timeOffset
        step.repeats = Double(animation.repeatCount)
        step.repeatDuration = animation.repeatDuration
        step.reverses = animation.autoreverses
        step.removes = animation.isRemovedOnCompletion
        let fill = animation.fillMode
        step.before = fill == .backwards || fill == .both
        step.after = fill == .forwards || fill == .both
        if let group = animation as? CAAnimationGroup {
            _ = loom_curve_continue(curve(group.timingFunction), 0, 0, 0, &step, nil, 0)
            guard step.active else { return }
            for child in group.animations ?? [] {
                apply(child, parentTime: step.time, inGroup: true, inherited: step.duration, model: model, to: &shown)
            }
            return
        }
        guard let property = animation as? CAPropertyAnimation else { return }
        switch property.keyPath {
        case "position": step.property = LoomPositionXY
        case "position.x": step.property = LoomPositionX
        case "position.y": step.property = LoomPositionY
        case "bounds": step.property = LoomBoundsRect
        case "bounds.origin": step.property = LoomBoundsOrigin
        case "bounds.origin.x": step.property = LoomBoundsX
        case "bounds.origin.y": step.property = LoomBoundsY
        case "bounds.size.width": step.property = LoomBoundsWidth
        case "bounds.size.height": step.property = LoomBoundsHeight
        default: return
        }
        step.model = model
        step.shown = shown
        step.additive = property.isAdditive
        func read(_ value: Any?) -> LoomControlRect? {
            switch step.property {
            case LoomPositionXY, LoomBoundsOrigin:
                guard let point = (value as? NSValue)?.pointValue else { return nil }
                return LoomControlRect(x: point.x, y: point.y, width: 0, height: 0)
            case LoomBoundsRect:
                return (value as? NSValue).map { LoomControlRect($0.rectValue) }
            default:
                return (value as? NSNumber).map { LoomControlRect(x: $0.doubleValue, y: 0, width: 0, height: 0) }
            }
        }
        let timing: LoomParsedCurve
        let from, to: Any?
        if let basic = animation as? CABasicAnimation {
            if let spring = basic as? CASpringAnimation {
                timing = LoomParsedCurve(duration: 0, delay: 0, a: spring.mass, b: spring.stiffness, c: spring.damping, d: spring.initialVelocity, kind: 7)
            } else {
                timing = curve(basic.timingFunction)
            }
            from = basic.fromValue
            to = basic.toValue
        } else if let keys = animation as? CAKeyframeAnimation, let values = keys.values, !values.isEmpty {
            let times = keys.keyTimes?.map(\.doubleValue)
            guard times == nil || times?.count == values.count else { return }
            step.count = values.count
            step.discrete = keys.calculationMode == .discrete
            _ = loom_curve_continue(curve(keys.timingFunction), 0, 0, 0, &step, times ?? [], times?.count ?? 0)
            guard step.active else { return }
            from = values[step.lower]
            to = values[step.upper]
            let functions = keys.timingFunctions
            timing = curve(functions.flatMap { $0.indices.contains(step.lower) ? $0[step.lower] : nil })
        } else { return }
        if let value = read(from) {
            step.start = value
            step.hasFrom = true
        }
        if let value = read(to) {
            step.end = value
            step.hasTo = true
        }
        _ = loom_curve_continue(timing, 0, 0, 0, &step, nil, 0)
        if step.active { shown = step.shown }
    }
}

extension LoomResidualCurve {
    package static func progress(_ a: CAAnimation, elapsed: Double) -> Double {
        let speed = a.speed == 0 ? 1 : Double(a.speed)
        let t = max(0, elapsed * speed)
        if let s = a as? CASpringAnimation { return t >= s.duration ? 1 : spring(s, t) }
        guard let b = a as? CABasicAnimation, b.duration > 0 else { return 1 }
        let x = min(max(t / b.duration, 0), 1)
        guard let function = b.timingFunction else { return x }
        let curve = LoomLayerPresentation.curve(function)
        return min(max(LoomAnimationTiming.bezier(curve.a, curve.b, curve.c, curve.d, x), 0), 1)
    }

    package static func spring(_ s: CASpringAnimation, _ t: Double) -> Double {
        spring(mass: Double(s.mass), stiffness: Double(s.stiffness), damping: Double(s.damping), velocity: Double(s.initialVelocity), at: t)
    }
}
