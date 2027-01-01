import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

final class LoomGlassTier {
    let host = LoomGlassHostView(frame: .zero)
    let group: LoomHostedGlassGroup
    let spacing: CGFloat
    weak var owner: LoomHostedGlassGroupSlot?
    var members: [LoomHostedGlassSlot] = []
    var size: CGSize = .zero
    var pendingSize: CGSize?

    init(_ group: LoomHostedGlassGroup, spacing: CGFloat) {
        self.group = group
        self.spacing = spacing
        host.clipsToBounds = false
        host.wantsLayer = true
        host.layer?.masksToBounds = false
        host.layerContentsRedrawPolicy = .never
        host.autoresizesSubviews = false
        group.view.frame = .zero
        host.addSubview(group.view)
    }
}

final class LoomHostedGlassGroupSlot {
    let spacing: CGFloat
    weak var layer: LoomLayer?
    var tiers: [LoomGlassTier] = []
    var membershipDirty = true

    init(spacing: CGFloat) { self.spacing = spacing }

    var blends: Bool { spacing > 0 }
}

extension LoomGlassTier: GlassLifecycleTier, LoomGlassTierMember {}
extension LoomHostedGlassGroupSlot: GlassLifecycleGroup {}
extension LoomHostedGlassSlot: GlassLifecycleMember {}

extension LoomPageLayers {
    func applyGlassGroup(_ l: LoomLayer, spacing: CGFloat) {
        let update = GlassGroupLifecyclePolicy.Update(existing: l.surface?.glassGroup?.spacing, spacing: spacing,
                                                      hasFactory: glassGroupFactory != nil, hasHost: hostView != nil)
        if update.recycle, let existing = l.surface?.glassGroup {
            recycleGlassGroup(existing)
            l.surface?.glassGroup = nil
        }
        guard update.enabled else { return }
        let surface = l.surfaceIfNeeded()
        let slot = surface.glassGroup ?? LoomHostedGlassGroupSlot(spacing: spacing)
        if surface.glassGroup == nil {
            surface.glassGroup = slot
            liveGlassGroups[ObjectIdentifier(slot)] = slot
        }
        slot.layer = l
        if slot.blends { return }
        LoomLayerTransaction.still { for (i, tier) in slot.tiers.enumerated() { mountGlassTier(tier, at: i, in: l) } }
    }

    private func mountGlassTier(_ tier: LoomGlassTier, at index: Int, in l: LoomLayer) {
        guard let view = hostView?.appKitView, let root = view.layer as? LoomRootLayer, let hl = tier.host.layer else { return }
        root.pinned.insert(ObjectIdentifier(hl))
        if tier.host.superview !== view { view.addSubview(tier.host) }
        let subs = l.sublayers ?? []
        let blends = tier.owner?.blends == true
        let position = blends
            ? LoomGlassTierLayoutPlan.blendingPosition(of: hl, in: subs, isContent: Self.staysAboveGlass)
            : LoomGlassTierLayoutPlan.position(of: hl, at: index, in: subs)
        switch position {
        case .keep: break
        case .top: l.addSublayer(hl)
        case let .at(index): l.insertSublayer(hl, at: UInt32(index))
        case let .below(index): l.insertSublayer(hl, below: subs[index])
        }
        let size = l.bounds.size
        switch LoomGlassTierLayoutPlan.resize(from: tier.size, to: size, blends: blends) {
        case .keep: tier.pendingSize = nil
        case .wait: tier.pendingSize = size
        case .now: layoutGlassTier(tier, size: size)
        }
    }

    private static func staysAboveGlass(_ l: CALayer) -> Bool {
        !LoomLayerOrder.isUnderlay(l)
    }

    private func layoutGlassTier(_ tier: LoomGlassTier, size: CGSize) {
        tier.pendingSize = nil
        tier.size = size
        tier.host.frame = CGRect(origin: .zero, size: size)
        tier.group.layout(size: size)
    }

    private func settleGlassTierSize(_ tier: LoomGlassTier) {
        guard let size = tier.pendingSize else { return }
        let kept = LoomGlassTierLayoutPlan.keptBounds(currentWidth: tier.size.width, nextWidth: size.width, height: size.height)
        if !LoomGlassTierLayoutPlan.allMembersFit(kept: kept, frames: tier.members.map(\.placed)) { layoutGlassTier(tier, size: size) }
    }

    private func makeGlassTier(_ g: LoomHostedGlassGroupSlot) -> LoomGlassTier? {
        guard let l = g.layer,
              let tier = glassTierPool.acquire(existingCount: g.tiers.count, spacing: g.spacing, make: {
                  glassGroupFactory?(g.spacing).map { LoomGlassTier($0, spacing: g.spacing) }
              }) else { return nil }
        tier.owner = g
        g.tiers.append(tier)
        LoomLayerTransaction.still { mountGlassTier(tier, at: g.tiers.count - 1, in: l) }
        return tier
    }

    func recycleGlassGroup(_ g: LoomHostedGlassGroupSlot, reattachMembers: Bool = true) {
        let tiers = g.tiers
        g.tiers = []
        for tier in tiers {
            let pool = tier.teardown(reattach: reattachMembers, leave: {
                leaveGlassGroup($0, from: tier)
            }, attach: { m in
                if let owner = m.owner as? LoomLayer, owner.surface?.hostedGlass === m {
                    attachStandaloneGlass(m, owner)
                }
            }, unmount: {
                if let hl = tier.host.layer {
                    (hostView?.hostLayer as? LoomRootLayer)?.pinned.remove(ObjectIdentifier(hl))
                }
                tier.host.removeFromSuperview()
                tier.host.layer?.removeFromSuperlayer()
                tier.owner = nil
                tier.size = .zero
                tier.pendingSize = nil
            }, poolCount: glassTierPool.count)
            if pool { glassTierPool.recycle(tier) }
        }
        g.layer = nil
        liveGlassGroups[ObjectIdentifier(g)] = nil
    }

    func leaveGlassGroup(_ m: LoomHostedGlassSlot, from tier: LoomGlassTier) {
        tier.leave(m, cancelPlacement: {
            m.refreshPlacement = false
            let views = [m.glass.view] + m.glass.view.subviews
            for layer in m.placedLayers + views.compactMap(\.layer) {
                for key in layer.animationKeys() ?? [] {
                    let path = (layer.animation(forKey: key) as? CAPropertyAnimation)?.keyPath ?? key
                    if LoomGlassPlacementCurve.isGeometryPath(path) {
                        layer.removeAnimation(forKey: key)
                    }
                }
            }
        }, resetTransform: {
            if m.pressTransform != nil {
                LoomLayerTransaction.still { tier.group.press(m.glass, transform: CATransform3DIdentity, spring: nil) }
                m.pressTransform = nil
            }
        }, detach: {
            tier.group.remove(m.glass)
            m.glass.view.alphaValue = 1
            m.glass.view.frame = .zero
            m.group = nil
            m.placedLayers = []
        })
    }

    func attachStandaloneGlass(_ slot: LoomHostedGlassSlot, _ l: LoomLayer) {
        guard let spec = slot.spec else { return }
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        guard slot.mount(in: self, owner: l) != nil else { return }
        let size = l.bounds.size
        slot.resizeWrapper(size)
        slot.glass.update(spec, size: size, transition: nil)
        slot.size = size
        slot.generation = themeGeneration
    }

    func glassGroupFrame(_ m: LoomHostedGlassSlot, in tier: LoomGlassTier) -> CGRect? {
        guard let o = m.owner, let gl = tier.owner?.layer else { return nil }
        if tier.owner?.blends == true { return loomSnapPixels(LoomGlassMemberPress.restingFrame(of: o, in: gl), scale: scale) }
        return o.convert(o.bounds, to: gl)
    }

    func joinGlassGroup(_ slot: LoomHostedGlassSlot, _ g: LoomHostedGlassGroupSlot, owner l: LoomLayer) -> LoomGlassTier? {
        guard let gl = g.layer else { return nil }
        if let current = slot.group, current.owner === g { slot.owner = l; return current }
        let f = g.blends ? .null : l.convert(l.bounds, to: gl)
        let tier: LoomGlassTier
        switch LoomGlassTierChoice.next(blends: g.blends, tiers: g.tiers.count, limit: LoomGlassTierLayoutPlan.tierLimit, hasRoom: {
            LoomGlassTierChoice.hasRoom(for: f, beside: g.tiers[$0].members, spacing: g.spacing) { $0.placed }
        }, isCovered: { false }) {
        case .refuse: return nil
        case let .join(index): tier = g.tiers[index]
        case .make:
            guard let made = makeGlassTier(g) else { return nil }
            tier = made
        }
        if let old = slot.group { leaveGlassGroup(slot, from: old) }
        else { slot.unmount(from: hostView?.hostLayer as? LoomRootLayer) }
        tier.group.add(slot.glass)
        tier.members.append(slot)
        slot.group = tier
        slot.placed = .null
        slot.placedLayers = []
        slot.owner = l
        return tier
    }

    func placeGlassMember(_ m: LoomHostedGlassSlot, in tier: LoomGlassTier) {
        if tier.owner?.blends == true { return placeBlendingGlassMember(m, in: tier) }
        guard let f = glassGroupFrame(m, in: tier), f != m.placed else { return }
        m.placed = f
        m.placedLayers = tier.group.place(m.glass, frame: f, transition: nil)
    }

    private func placeBlendingGlassMember(_ member: LoomHostedGlassSlot, in tier: LoomGlassTier) {
        guard let frame = glassGroupFrame(member, in: tier),
              let layer = member.owner else { return }
        if member.glass.view.alphaValue != CGFloat(layer.opacity) { member.glass.view.alphaValue = CGFloat(layer.opacity) }
        defer { member.refreshPlacement = false }
        switch LoomGlassMemberMove.next(to: frame, placed: member.placed, refreshes: member.refreshPlacement) {
        case .keep: return
        case let .refresh(target):
            member.placedLayers = tier.group.place(member.glass, frame: target, transition: nil)
            return
        case .move: break
        }
        member.placed = frame
        let transition = (layer.animation(forKey: "loom.resize.bounds") as? CABasicAnimation).map {
            LoomGlassTransition(duration: $0.duration, timingFunction: $0.timingFunction ?? CAMediaTimingFunction(name: .easeOut))
        }
        member.placedLayers = tier.group.place(member.glass, frame: frame, transition: transition)
    }

    func reconcileGlassMembers(_ group: LoomHostedGlassGroupSlot) {
        let ordered = group.layer?.sublayers?.last?.sublayers?.compactMap { $0.rustGlassLayer?.surface?.hostedGlass } ?? []
        if group.blends, !group.membershipDirty, let tier = group.tiers.first, tier.members.elementsEqual(ordered, by: { $0 === $1 }) { return }
        group.membershipDirty = false
        GlassGroupLifecyclePolicy.reconcile(tier: { group.tiers.first }, ordered: ordered, leave: { member, tier in
            leaveGlassGroup(member, from: tier)
            if let layer = member.owner as? LoomLayer { attachStandaloneGlass(member, layer) }
        }, join: { member in
            if let layer = member.owner as? LoomLayer, let tier = joinGlassGroup(member, group, owner: layer), !group.blends { placeGlassMember(member, in: tier) }
        }, belongs: { $0.group === $1 }, order: orderBlendingGlass)
    }

    private func orderBlendingGlass(_ tier: LoomGlassTier, _ ordered: [LoomHostedGlassSlot]) {
        tier.reorder(ordered) { tier.group.setOrder($0.map(\.glass)) }
    }

    func replaceBlendingGlass(_ old: LoomHostedGlassSlot, with member: LoomHostedGlassSlot, in tier: LoomGlassTier) {
        let ordered = tier.replacing(old, with: member)
        let pressed = old.pressTransform
        leaveGlassGroup(old, from: tier)
        recycleHostedGlass(old)
        tier.group.add(member.glass)
        tier.members.append(member)
        member.group = tier
        if let pressed {
            member.pressTransform = pressed
            tier.group.press(member.glass, transform: pressed, spring: nil)
        }
        orderBlendingGlass(tier, ordered)
    }

    func placeGlassGroups() {
        LoomLayerTransaction.begin(animated: false)
        for group in liveGlassGroups.values where group.blends && (group.membershipDirty || group.tiers.first?.size != group.layer?.bounds.size) {
            if group.membershipDirty { reconcileGlassMembers(group) }
            mountBlendingGlassTier(group.layer)
        }
        for group in liveGlassGroups.values { placeGlassGroup(group) }
        LoomLayerTransaction.commit()
    }

    func placeGlassGroup(_ group: LoomHostedGlassGroupSlot) {
        for tier in group.tiers {
            for member in tier.members { placeGlassMember(member, in: tier) }
            if tier.pendingSize != nil { settleGlassTierSize(tier) }
        }
    }

    func mountBlendingGlassTier(_ layer: LoomLayer?) {
        guard let layer, let group = layer.surface?.glassGroup, group.blends, let tier = group.tiers.first else { return }
        LoomLayerTransaction.still { mountGlassTier(tier, at: 0, in: layer) }
    }
}

extension LoomGlassMemberPress {
    fileprivate static func anchor(of layer: CALayer, in group: CALayer) -> CGPoint? {
        layer.superlayer?.convert(layer.position, to: group)
    }

    static func apply(to layer: CALayer, in tier: LoomGlassTier, transform: CATransform3D, spring: LoomSpring?) {
        guard let group = tier.owner?.layer, let modelAnchor = anchor(of: layer, in: group) else { return }
        let released = CATransform3DIsIdentity(transform)
        for member in tier.members where !member.placed.isNull {
            guard let owner = member.owner, owner === layer || owner.isDescendant(of: layer) else { continue }
            let target = released ? transform : CATransform3D(LoomGlassMemberPress.target(LoomTransform3D(transform), of: member.placed, around: modelAnchor))
            guard !CATransform3DEqualToTransform(member.pressTransform ?? CATransform3DIdentity, target) else { continue }
            member.pressTransform = released ? nil : target
            tier.group.press(member.glass, transform: target, spring: spring)
        }
    }
}

extension CALayer {
    func isDescendant(of ancestor: CALayer) -> Bool {
        var c = superlayer
        while let x = c {
            if x === ancestor { return true }
            c = x.superlayer
        }
        return false
    }
}
