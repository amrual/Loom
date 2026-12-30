import Foundation

package enum LoomGlassTierChoice: Equatable {
    case join(Int)
    case make
    case refuse

    package static let limit = 3

    package static func next(blends: Bool, tiers: Int, limit: Int, hasRoom: (Int) -> Bool, takes: (Int) -> Bool = { _ in true }, isCovered: () -> Bool) -> Self {
        if blends { return tiers > 0 ? .join(0) : .make }
        let above = (0..<tiers).last { !hasRoom($0) }.map { $0 + 1 } ?? 0
        let free = (above..<tiers).first(where: takes)
        if free == nil && tiers >= limit || isCovered() { return .refuse }
        return free.map { .join($0) } ?? .make
    }

    package static func hasRoom<Members: Sequence>(for frame: CGRect, beside members: Members, spacing: CGFloat, placed: (Members.Element) -> CGRect) -> Bool {
        let gap = spacing + 0.5
        return !members.contains { member in
            let other = placed(member)
            return !other.isNull && other.insetBy(dx: -gap, dy: -gap).intersects(frame)
        }
    }
}
