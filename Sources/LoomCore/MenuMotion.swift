import CLoomBridge
import Foundation

public enum LoomMenuBackdrop: Equatable { case glass, blur, veil }

public struct LoomMenuShadow: Equatable {
    public var radius: CGFloat, opacity: Float, drop: CGFloat = 0

    public static let menu = LoomMenuShadow(radius: 8, opacity: 0.2)
    public static let glassMenu = LoomMenuShadow(radius: 8, opacity: 0.32, drop: 3)
}

public struct LoomMenuMotion: Equatable {
    public var show: Double?, hide: Double?

    package let reveal: [UInt8]

    public init(show: Double?, hide: Double?, reveal: Value? = nil) {
        (self.show, self.hide) = (show.map { max(0, $0) }, hide.map { max(0, $0) })
        self.reveal = reveal.map(LoomRustPacket.compactRecord) ?? []
    }

    public static func == (lhs: Self, rhs: Self) -> Bool {
        (lhs.show, lhs.hide) == (rhs.show, rhs.hide) && (lhs.reveal == rhs.reveal || lhs.plan == rhs.plan)
    }

    private var plan: [Double] {
        var growth = LoomMenuGrowth(from: CGPoint(x: 0, y: 1), in: CGRect(x: 0, y: 0, width: 1, height: 1), flipped: false)
        growth.seconds = 0.25
        let (grown, frames) = growth.frames(reveal)
        return [grown.band] + frames.flatMap { [Double($0.rect.tokenRect.width), Double($0.rect.tokenRect.height), $0.opacity, $0.fadeStart] }
    }
}

public struct LoomMenuBubble {
    public static let appearScale: CGFloat = 0.42, fadeDuration = 0.2
    package static let fadeStart = 0.1

    public static func pose(opened: Double?, closed: Double?, at time: Double, still: Bool, restingRadius: CGFloat, size: CGSize) -> (scale: Double, opacity: Double, radius: Double, isMoving: Bool)? {
        let pose = loom_menu_pose(opened ?? .nan, closed ?? .nan, time, still, restingRadius, size.width, size.height)
        return pose.fraction < 0 ? nil : (pose.scale, pose.opacity, pose.radius, pose.fraction > 0)
    }
}

extension LoomMenuGrowth {
    package init(from anchor: CGPoint, in bounds: CGRect, at position: CGPoint = CGPoint(x: 0.5, y: 0.5), flipped: Bool, strip: Bool = false) {
        self.init()
        (shape, width, height) = (LoomControlRect(bounds), bounds.width, bounds.height)
        (x, y, anchorX, anchorY) = (anchor.x, anchor.y, position.x, position.y)
        (seconds, self.flipped, self.strip) = (.nan, flipped, strip)
    }

    package func frames(_ reveal: [UInt8] = []) -> (LoomMenuGrown, [LoomMenuFrame]) {
        var frames = [LoomMenuFrame](), grown = LoomMenuGrown()
        repeat {
            frames = .init(repeating: .init(), count: max(128, grown.count))
            grown = loom_menu_reveal(self, reveal, reveal.count, &frames, frames.count)
        } while grown.count > frames.count
        return (grown, Array(frames.prefix(grown.count)))
    }
}
