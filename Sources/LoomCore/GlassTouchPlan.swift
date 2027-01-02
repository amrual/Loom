import Foundation
import LoomGeometry

public enum LoomGlassPressAnswer {
    case glass(Element)
    case outside
    case nobody
}

public enum LoomGlassTouchPlan {
    public static func isInteractive(_ e: Element) -> Bool {
        guard case let .record(backdrop) = e.style.backdrop, backdrop["material"]?.text == "glass" else { return false }
        return backdrop["interactive"]?.isTruthy == true
    }

    public static func target(_ e: Element) -> Element? {
        var next: Element? = e
        while let x = next {
            if isInteractive(x) { return x }
            next = x.parent
        }
        return ancestorPressed(e)
    }

    public static func answer(to e: Element) -> LoomGlassPressAnswer {
        guard !e.style.disabled else { return .nobody }
        guard let glass = target(e) else { return .outside }
        return glass.style.disabled ? .nobody : .glass(glass)
    }

    public static func ancestorPressed(_ e: Element) -> Element? {
        for child in e.children {
            if isInteractive(child), case let .record(backdrop) = child.style.backdrop, backdrop["ancestorPress"]?.isTruthy == true { return child }
            if child.kind.isTransparent, let found = ancestorPressed(child) { return found }
        }
        return nil
    }

    public static func delta(from start: CGPoint, to point: CGPoint, tracking: Bool) -> CGPoint {
        tracking ? CGPoint(x: point.x - start.x, y: point.y - start.y) : .zero
    }

    public static func stretch(size: CGSize, tracking: Bool, delta: CGPoint, lift: Double = 4) -> LoomGlassStretch {
        guard tracking else { return .identity }
        let w = max(1, Double(size.width)), h = max(1, Double(size.height)), aspect = w / h, base = 1 + lift / max(w, h)
        let x = Double(delta.x) / aspect, y = Double(delta.y), length = (x * x + y * y).squareRoot()
        if length == 0 { return LoomGlassStretch(scaleX: base, scaleY: base, tx: 0, ty: 0) }
        let nx = x / length, ny = y / length, k = -1 / ((length / h) / (5 * aspect) + 1) + 1
        let a = 1 + ((h + 16 / aspect) / h - 1) * k * aspect * abs(abs(nx) - abs(ny))
        let (sx, sy) = abs(nx) > abs(ny) ? (base * a, base * (1 / a)) : (base * (1 / a), base * a)
        return LoomGlassStretch(scaleX: sx, scaleY: sy, tx: nx * 24 * k, ty: ny * 24 * k)
    }
}

public struct LoomGlassStretch: Equatable {
    public var scaleX, scaleY, tx, ty: Double

    public init(scaleX: Double, scaleY: Double, tx: Double, ty: Double) { (self.scaleX, self.scaleY, self.tx, self.ty) = (scaleX, scaleY, tx, ty) }

    public static let identity = LoomGlassStretch(scaleX: 1, scaleY: 1, tx: 0, ty: 0)

    public var transform: LoomTransform3D {
        var transform = LoomTransform3D.identity
        (transform.m11, transform.m22, transform.m41, transform.m42) = (CGFloat(scaleX), CGFloat(scaleY), CGFloat(tx), CGFloat(ty))
        return transform
    }
}

public struct LoomGlassPressSpringParameters: Equatable {
    public let mass, stiffness, damping: CGFloat

    public init(mass: CGFloat, stiffness: CGFloat, damping: CGFloat) { (self.mass, self.stiffness, self.damping) = (mass, stiffness, damping) }

    public static let liftOn = Self(mass: 1.36, stiffness: 568, damping: 39.7)
    public static let liftOff = Self(mass: 2, stiffness: 460, damping: 21.8)
    public static let barLiftOn = Self(mass: 1, stiffness: 411, damping: 25.5)
    public static let barLiftOff = Self(mass: 1, stiffness: 311.5, damping: 21.4)

    public var curve: LoomCurve {
        let mass = Double(mass), stiffness = Double(stiffness), damping = Double(damping)
        return LoomCurve(kind: .spring(mass: mass, stiffness: stiffness, damping: damping), duration: LoomCurve.settling(mass: mass, stiffness: stiffness, damping: damping), delay: 0)
    }
}
