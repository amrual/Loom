import Foundation
import LoomCore

enum GlassGroupLifecyclePolicy {
    struct Update: Equatable {
        let enabled: Bool, recycle: Bool

        init(existing: CGFloat?, spacing: CGFloat, hasFactory: Bool, hasHost: Bool) {
            enabled = spacing >= 0 && hasFactory && hasHost
            recycle = existing != nil && (!enabled || existing != spacing)
        }
    }

    static func reconcile<Tier: GlassLifecycleTier>(tier: () -> Tier?, ordered: [Tier.Member],
                                                    leave: (Tier.Member, Tier) -> Void, join: (Tier.Member) -> Void,
                                                    belongs: (Tier.Member, Tier) -> Bool, order: (Tier, [Tier.Member]) -> Void) {
        if let current = tier() {
            let reached = Set(ordered.map(ObjectIdentifier.init))
            for member in current.members where !reached.contains(ObjectIdentifier(member)) {
                leave(member, current)
            }
        }
        for member in ordered { join(member) }
        if let current = tier() { order(current, ordered.filter { belongs($0, current) }) }
    }
}

protocol GlassLifecycleGroup: AnyObject {
    var blends: Bool { get }
    var membershipDirty: Bool { get set }
}

protocol GlassLifecycleMember: AnyObject {
    var placed: CGRect { get set }
    var size: CGSize { get set }
    var generation: Int { get set }
}

protocol GlassLifecycleTier: AnyObject {
    associatedtype Member: GlassLifecycleMember
    associatedtype Group: GlassLifecycleGroup
    var owner: Group? { get }
    var members: [Member] { get set }
}

extension GlassLifecycleTier {
    func teardown(reattach: Bool, leave: (Member) -> Void,
                  attach: (Member) -> Void, unmount: () -> Void, poolCount: @autoclosure () -> Int) -> Bool {
        for member in members {
            leave(member)
            if reattach { attach(member) }
        }
        unmount()
        return LoomGlassTierLayoutPlan.shouldPoolTier(poolCount: poolCount())
    }

    func leave(_ member: Member, cancelPlacement: () -> Void, resetTransform: () -> Void, detach: () -> Void) {
        if owner?.blends == true { cancelPlacement() }
        resetTransform()
        members.removeAll { $0 === member }
        detach()
        member.placed = .null
        member.size = .zero
        member.generation = -1
    }

    func reorder(_ ordered: [Member], setOrder: ([Member]) -> Bool) {
        guard !members.elementsEqual(ordered, by: { $0 === $1 }) else { return }
        if setOrder(ordered) {
            members = ordered
        } else {
            owner?.membershipDirty = true
        }
    }

    func replacing(_ old: Member, with member: Member) -> [Member] {
        members.map { $0 === old ? member : $0 }
    }
}
