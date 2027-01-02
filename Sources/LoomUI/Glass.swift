import Foundation
import LoomCore
import LoomCoreAnimationCA
import LoomGeometry

final class LoomGlassLayer: LoomActionlessCALayer {}

final class LoomGlassOutlineMask: LoomActionlessShape {}

enum LoomGlassTemplates: GlassTemplateSource {
    static var cache: [LoomGlassKey: Data] = [:]

    static func clone(_ key: LoomGlassKey) -> [CALayer]? {
        guard let d = data(key) else { return nil }
        let u = try? NSKeyedUnarchiver(forReadingFrom: d)
        u?.requiresSecureCoding = false
        return u?.decodeObject(forKey: NSKeyedArchiveRootObjectKey) as? [CALayer]
    }
}

final class LoomGlass {
    let root = LoomGlassLayer()
    private(set) var key: LoomGlassKey?
    private var sized: [CALayer] = []
    private var rounded: [CALayer] = []
    private var backdrop: CALayer?
    private var surface = LoomGlassTemplatePlan.Surface.template
    private var fallback: Bool { surface != .template }
    private var fill: CAShapeLayer?

    init() {
        root.anchorPoint = .zero
        root.masksToBounds = false
        root.isGeometryFlipped = true
    }

    private func setSurface(_ next: LoomGlassTemplatePlan.Surface, tint: CGColor?) {
        if fallback && next == .template {
            root.cornerRadius = 0
        }
        surface = next
        root.backgroundColor = next == .rounded ? tint : nil
        root.borderWidth = next.borderWidth
        root.masksToBounds = next.masksToBounds
    }

    func configure(key: LoomGlassKey, tint: CGColor, border: CGColor) {
        guard let replacement = LoomGlassTemplatePlan.replacement(for: key, replacing: self.key, clone: LoomGlassTemplates.clone) else { return }
        self.key = key
        root.sublayers = nil
        (fill, backdrop) = (nil, nil)
        (sized, rounded) = ([], [])
        setSurface(replacement.surface, tint: tint)
        if replacement.surface == .template {
            root.borderColor = nil
            root.backgroundFilters = nil
            func walk(_ l: CALayer) {
                l.delegate = LoomActionlessDelegate.shared
                if LoomGlassTemplatePlan.matchesTemplateSize(l.frame) { sized.append(l) }
                if LoomGlassTemplatePlan.matchesTemplateCornerRadius(l.cornerRadius) { rounded.append(l) }
                if (l.filters as? [NSObject])?.contains(where: { ($0.value(forKey: "name") as? String) == LoomGlassTemplatePlan.backdropFilterName }) == true { backdrop = l }
                for s in l.sublayers ?? [] { walk(s) }
            }
            for p in replacement.layers {
                walk(p)
                if !sized.contains(where: { $0 === p }) { sized.append(p) }
                root.addSublayer(p)
            }
        } else {
            root.borderColor = border
            root.backgroundFilters = LoomAlphaFilter.blur(20).map { [$0] }
        }
    }

    func layout(size: CGSize, radius: CGFloat, bleed: CGFloat, refraction: CGFloat, height: CGFloat) {
        let frame = CGRect(origin: .zero, size: size)
        root.frame = frame
        if fallback {
            root.cornerRadius = radius
            return
        }
        for l in sized { l.frame = frame }
        for l in rounded { l.cornerRadius = radius }
        backdrop?.setValue(bleed, forKeyPath: "filters.glassBackground.inputBleedAmount")
        backdrop?.setValue(bleed, forKeyPath: "filters.glassBackground.inputBleedHeight")
        backdrop?.setValue(refraction, forKeyPath: "filters.glassBackground.inputInnerRefractionAmount")
        backdrop?.setValue(height, forKeyPath: "filters.glassBackground.inputInnerRefractionHeight")
    }

    func outline(_ path: CGPath?, tint: CGColor?) {
        let next = surface.withOutline(hasPath: path != nil, hasTint: tint != nil)
        if next != surface {
            setSurface(next, tint: tint)
            if next == .rounded {
                fill?.removeFromSuperlayer()
                fill = nil
            }
        }
        guard next == .outline, let path, let tint else { return }
        let layer = fill ?? LoomGlassOutlineMask()
        if fill == nil {
            fill = layer
            root.insertSublayer(layer, at: 0)
        }
        layer.frame = root.bounds
        layer.path = path
        layer.fillColor = tint
    }

    func reset() {
        root.removeFromSuperlayer()
        for l in sized { l.removeAllAnimations() }
        for l in rounded { l.removeAllAnimations() }
        backdrop?.removeAllAnimations()
        root.removeAllAnimations()
    }
}

final class LoomRootLayer: CALayer {
    var pinned = LoomPinnedLayers()

    func isPinned(_ layer: CALayer) -> Bool { pinned.contains(layer) }

    override var sublayers: [CALayer]? {
        get { super.sublayers }
        set { super.sublayers = pinned.unpinned(newValue) }
    }

    override func addSublayer(_ layer: CALayer) {
        if !isPinned(layer) { super.addSublayer(layer) }
    }

    override func insertSublayer(_ layer: CALayer, at idx: UInt32) {
        if !isPinned(layer) { super.insertSublayer(layer, at: idx) }
    }

    override func insertSublayer(_ layer: CALayer, above sibling: CALayer?) {
        if !isPinned(layer) { super.insertSublayer(layer, above: sibling) }
    }

    override func insertSublayer(_ layer: CALayer, below sibling: CALayer?) {
        if !isPinned(layer) { super.insertSublayer(layer, below: sibling) }
    }

    override func replaceSublayer(_ old: CALayer, with new: CALayer) {
        if isPinned(new) { old.removeFromSuperlayer() }
        else { super.replaceSublayer(old, with: new) }
    }
}

extension LoomGlassSpecPolicy {
    static func lightness(_ c: CGColor) -> CGFloat {
        guard let rgb = c.converted(to: LoomRasterSpace.sRGB, intent: .defaultIntent, options: nil)?.components, rgb.count >= 3 else { return 1 }
        return LoomGlassSpecPolicy.lightness(rgb)
    }
}

extension LoomPageLayers {
    func glassOutline(_ l: CALayer, _ data: String) -> CGPath? {
        guard !data.isEmpty, let path = LoomPathData.path(data) else { return nil }
        var fit = LoomEffectGeometry.fit(path.boundingBoxOfPath, in: l.bounds)
        return path.copy(using: &fit)
    }
}

extension LoomPageLayers {
    func applyHostedGlass(_ l: LoomLayer, image: String?, path: String, clipRadius: CGFloat, spec: LoomGlassSpec, factory: LoomGlassFactory,
                          group: LoomHostedGlassGroupSlot?, flags: UInt32) {
        guard hostView?.hostLayer is LoomRootLayer else { return }
        let surface = l.surfaceIfNeeded()
        let take = (flags >> 16) & 63
        let park = (flags >> 22) & 63
        let current = surface.hostedGlass
        let keep = flags & (1 << 28) != 0
        let replacing = flags & (1 << 30) != 0
        if !keep && !replacing, let current {
            recycleHostedGlass(current, park: park)
            surface.hostedGlass = nil
        }
        let reused = keep ? current : take == 0 ? nil : hostedGlassPool.removeValue(forKey: take)
        guard let slot = reused ?? factory(spec).map({ LoomHostedGlassSlot($0) }) else { return }
        let pressed = replacing ? current?.pressTransform : nil
        if replacing, let current { recycleHostedGlass(current, park: park) }
        surface.hostedGlass = slot
        let size = l.bounds.size
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        let tier = glassTier(group, index: Int((flags >> 11) & 3))
        let updates = flags & (1 << 29) == 0 || reused == nil || slot.group !== tier
        if slot.group !== tier {
            if let old = slot.group { leaveGlassGroup(slot, from: old) }
            else { slot.unmount(from: hostView?.hostLayer as? LoomRootLayer) }
            if let tier {
                tier.group.add(slot.glass)
                tier.members.append(slot)
                tier.owner?.membershipDirty = true
                slot.group = tier
            }
        }
        if tier != nil {
            if updates {
                slot.glass.update(spec, size: size, transition: nil, layout: .deferred)
                slot.refreshPlacement = true
            }
            if let pressed { slot.press(pressed, spring: nil) }
            return
        }
        guard let hl = slot.mount(in: self, owner: l) else { return }
        let clip = flags & 16 != 0
        if hl.masksToBounds != clip { hl.masksToBounds = clip }
        if hl.cornerRadius != clipRadius { hl.cornerRadius = clipRadius }
        if clip, #available(macOS 10.15, *), hl.cornerCurve != .continuous { hl.cornerCurve = .continuous }
        if updates || hl.bounds.size != size {
            slot.resizeWrapper(size)
            slot.glass.update(spec, size: size, transition: nil)
        }
        switch LoomHostedGlassPoolPolicy.mask(image, images: theme.images, hasPath: !path.isEmpty) {
        case let .image(image):
            let mask = hl.mask.flatMap { $0 is LoomGlassOutlineMask ? nil : $0 } ?? CALayer()
            mask.frame = CGRect(origin: .zero, size: size)
            mask.contents = image
            if hl.mask !== mask { hl.mask = mask }
        case .outline:
            shapeGlass(hl, l, path)
        case .none:
            if hl.mask != nil { hl.mask = nil }
        }
    }

    func shapeGlass(_ target: CALayer, _ l: LoomLayer, _ data: String, offset: CGFloat = 0) {
        guard let outline = glassOutline(l, data) else {
            if target.mask is LoomGlassOutlineMask { target.mask = nil }
            return
        }
        let shiftValues = LoomHostedGlassPoolPolicy.shift(offset: offset, flipped: target.isGeometryFlipped, height: target.bounds.height)
        var shift = CGAffineTransform(a: 1, b: 0, c: 0, d: shiftValues.scaleY, tx: shiftValues.x, ty: shiftValues.y)
        let path = outline.copy(using: &shift) ?? outline
        let mask = target.mask as? LoomGlassOutlineMask ?? LoomGlassOutlineMask()
        let frame = CGRect(origin: .zero, size: target.bounds.size)
        if mask.frame != frame { mask.frame = frame }
        if mask.path != path { mask.path = path }
        if target.mask !== mask { target.mask = mask }
    }

    func recycleHostedGlass(_ slot: LoomHostedGlassSlot, park: UInt32 = 0) {
        if let tier = slot.group { leaveGlassGroup(slot, from: tier) }
        slot.unmount(from: hostView?.hostLayer as? LoomRootLayer)
        if park != 0 { hostedGlassPool[park] = slot }
    }

    func applyGlass(_ l: LoomLayer, interactive: Bool, image: String?, path: String, clipRadius: CGFloat,
                    layout: (changed: Bool, radius: CGFloat, bleed: CGFloat, refraction: CGFloat, height: CGFloat)?,
                    group: LoomHostedGlassGroupSlot?, flags: UInt32, radius: CGFloat, strength: CGFloat, tint color: CGColor?) {
        if l.pressTransform != nil, !interactive {
            LoomGlassTouch.apply(l, nil, spring: nil)
        }
        let glass = flags & (1 << 14) == 0
        let hosted = flags & (1 << 15) != 0
        let baked = flags & 256 != 0
        let dark = flags & 1 != 0
        if !baked { dropBakedGlass(l) }
        if !glass || baked || hosted, let old = l.surface?.glass {
            recycleGlass(old)
            l.surface?.glass = nil
        }
        if !hosted, let old = l.surface?.hostedGlass {
            recycleHostedGlass(old, park: (flags >> 22) & 63)
            l.surface?.hostedGlass = nil
        }
        guard glass else { return }
        if baked, let fill = color?.components {
            let key = LoomBakedGlassKey(dark: dark, fill: fill, radius: radius, scale: scale, shadow: flags & 64 == 0, border: flags & 128 == 0)
            return applyBakedGlass(l, path, key)
        }
        if hosted, let factory = glassFactory {
            let spec = LoomGlassSpec(radius: radius, tint: color, tintAlpha: strength, appearance: flags & 2 == 0 ? nil : dark ? "dark" : "light",
                                     shadow: flags & 64 == 0, border: flags & 128 == 0, forceBlur: flags & 4 != 0, customTint: flags & 32 != 0)
            return applyHostedGlass(l, image: image, path: path, clipRadius: clipRadius, spec: spec, factory: factory, group: group, flags: flags)
        }
        guard let tint = color, let layout else { return }
        let border = dark ? LoomTheme.rgb(0xFFFFFF, 0.10) : LoomTheme.rgb(0x000000, 0.04)
        let rgba = (LoomTheme.srgbComponents(tint) ?? []).map { CGFloat(($0 * 1000).rounded() / 1000) }
        let key = LoomGlassKey(dark: dark, tint: rgba, shaped: !path.isEmpty)
        let surface = l.surfaceIfNeeded()
        let g = surface.glass ?? glassPool[key]?.popLast() ?? LoomGlass()
        let resize = layout.changed || surface.glass == nil || g.key != key
        if surface.glass == nil {
            if glassPool[key]?.isEmpty == true { glassPool[key] = nil }
            surface.glass = g
        }
        if g.root.superlayer !== l { l.insertSublayer(g.root, at: 0) }
        g.configure(key: key, tint: tint, border: border)
        if resize {
            g.layout(size: l.bounds.size, radius: layout.radius, bleed: layout.bleed, refraction: layout.refraction, height: layout.height)
        }
        shapeGlass(g.root, l, path)
        g.outline((g.root.mask as? LoomGlassOutlineMask)?.path, tint: tint)
    }

    func recycleGlass(_ g: LoomGlass) {
        g.reset()
        guard let key = g.key, LoomHostedGlassParkingPolicy.shouldRecycle(poolCount: glassPool[key]?.count ?? 0) else { return }
        glassPool[key, default: []].append(g)
    }
}
