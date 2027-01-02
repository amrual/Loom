import Foundation

public struct LoomViewTurn: Equatable {
    public let degrees: Double
    private let sine: CGFloat
    private let cosine: CGFloat

    public init?(_ degrees: CGFloat) {
        guard degrees.isFinite, degrees.truncatingRemainder(dividingBy: 360) != 0 else { return nil }
        self.degrees = Double(degrees)
        let quarters = degrees / 90
        if quarters == quarters.rounded() {
            let quarter = (Int(quarters.truncatingRemainder(dividingBy: 4)) + 4) % 4
            (sine, cosine) = ([0, 1, 0, -1][quarter], [1, 0, -1, 0][quarter])
        } else {
            (sine, cosine) = (sin(degrees * .pi / 180), cos(degrees * .pi / 180))
        }
    }

    public func apply(_ point: CGPoint, around center: CGPoint) -> CGPoint { turned(point, sine, around: center) }
    public func undo(_ point: CGPoint, around center: CGPoint) -> CGPoint { turned(point, -sine, around: center) }

    public func undo(_ rect: CGRect, around center: CGPoint) -> CGRect { rect.box { undo($0, around: center) } }

    package func transform(around center: CGPoint) -> CGAffineTransform {
        let origin = apply(.zero, around: center)
        return CGAffineTransform(a: cosine, b: sine, c: -sine, d: cosine, tx: origin.x, ty: origin.y)
    }

    private func turned(_ point: CGPoint, _ sine: CGFloat, around center: CGPoint) -> CGPoint {
        let across = point.x - center.x, down = point.y - center.y
        return CGPoint(x: center.x + across * cosine - down * sine, y: center.y + across * sine + down * cosine)
    }
}

package extension CGRect {
    func lowered(by height: CGFloat) -> CGRect { isNull ? self : CGRect(x: minX, y: minY, width: width, height: self.height + height) }

    @inlinable
    func box(_ place: (CGPoint) -> CGPoint) -> CGRect {
        guard !isNull else { return self }
        let a = place(CGPoint(x: minX, y: minY))
        let b = place(CGPoint(x: minX, y: maxY))
        let c = place(CGPoint(x: maxX, y: minY))
        let d = place(CGPoint(x: maxX, y: maxY))
        let left = min(min(a.x, b.x), min(c.x, d.x))
        let top = min(min(a.y, b.y), min(c.y, d.y))
        let right = max(max(a.x, b.x), max(c.x, d.x))
        let bottom = max(max(a.y, b.y), max(c.y, d.y))
        return CGRect(x: left, y: top, width: right - left, height: bottom - top)
    }
}
