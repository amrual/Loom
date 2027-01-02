import Foundation
import LoomGeometry

public struct OverlayEffectPlan: Equatable {
    public struct Flight: Equatable {
        public let from: CGPoint
        public let to: CGPoint
        public let elevation: CGFloat
        public let scale: Double

        public init(from: CGPoint, to: CGPoint, elevation: CGFloat, scale: Double) { (self.from, self.to, self.elevation, self.scale) = (from, to, elevation, scale) }

        public func pose(at progress: Double) -> (center: CGPoint, scale: CGFloat) {
            let place = progress * 9, leg = place >= 8 ? 8 : place > 0 ? Int(place) : 0, along = place - Double(leg)
            let a = LoomParabola.point(from: from, to: to, elevation: elevation, at: Double(leg) / 9)
            let b = LoomParabola.point(from: from, to: to, elevation: elevation, at: Double(leg + 1) / 9)
            return (CGPoint(x: a.x + (b.x - a.x) * along, y: a.y + (b.y - a.y) * along), CGFloat(1 + (scale - 1) * (1 - abs(progress * 2 - 1))))
        }
    }

    public let frame: CGRect
    public let duration: Double
    public let flight: Flight?

    package init?(_ reply: LoomRustReader?) {
        guard var reply, let frame = reply.rect(), let duration = reply.double() else { return nil }
        (self.frame, self.duration) = (frame, duration)
        guard let ax = reply.double(), let ay = reply.double(), let bx = reply.double(), let by = reply.double(), let elevation = reply.double(), let scale = reply.double() else { flight = nil; return }
        flight = Flight(from: CGPoint(x: ax, y: ay), to: CGPoint(x: bx, y: by), elevation: elevation, scale: scale)
    }
}
