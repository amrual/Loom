import LoomCore

extension LoomGlassTemplates {
    static var available: Bool = {
        #if arch(x86_64)
        return false
        #else
        return NSClassFromString("NSGlassEffectView") != nil
        #endif
    }()

    static func capture(_ key: LoomGlassKey) -> Data? {
        LoomNativeCapture.renderGlass(bounds: LoomGlassTemplatePlan.templateBounds, cornerRadius: LoomGlassTemplatePlan.templateCornerRadius, dark: key.dark,
                                       adaptiveAppearance: LoomGlassTemplatePlan.adaptiveAppearanceValue(dark: key.dark), tint: key.tint) { (layer: CALayer?) -> Data? in
            guard let layer, let sdf = find(layer), let parts = sdf.sublayers, !parts.isEmpty else { return nil }
            strip(sdf)
            return try? NSKeyedArchiver.archivedData(withRootObject: Array(sdf.sublayers ?? []), requiringSecureCoding: false)
        }
    }

    private static func find(_ l: CALayer) -> CALayer? {
        let name = NSStringFromClass(type(of: l))
        if LoomGlassTemplatePlan.isCustomSDFLayer(className: name) { return l }
        for s in l.sublayers ?? [] { if let f = find(s) { return f } }
        return nil
    }

    private static func strip(_ l: CALayer) {
        for s in l.sublayers ?? [] {
            if LoomGlassTemplatePlan.isPortalLayer(className: NSStringFromClass(type(of: s))) { s.removeFromSuperlayer() } else { strip(s) }
        }
    }
}

final class LoomHostedGlassSlot {
    private var wrapper: LoomGlassHostView?
    private(set) weak var layer: CALayer?
    let glass: LoomHostedGlass
    weak var group: LoomGlassTier?
    var placed: CGRect = .null
    var placedLayers: [CALayer] = []
    var refreshPlacement = false
    var pressTransform: CATransform3D?

    init(_ glass: LoomHostedGlass) {
        self.glass = glass
    }

    func mount(in host: LoomEffectHost, owner: LoomLayer) -> CALayer? {
        guard let view = host.hostView?.appKitView, let root = view.layer as? LoomRootLayer else { return nil }
        if layer == nil {
            if wrapper == nil && !glass.providesHost { wrapper = LoomGlassHostView(frame: .zero) }
            layer = (wrapper ?? glass.view).prepareGlassLayer()
        }
        guard let layer else { return nil }
        if let wrapper, glass.view.superview !== wrapper { wrapper.addSubview(glass.view) }
        let host = wrapper ?? glass.view
        root.pinned.insert(ObjectIdentifier(layer))
        if host.superview !== view { view.addSubview(host) }
        if owner.sublayers?.first !== layer { owner.insertSublayer(layer, at: 0) }
        return layer
    }

    func resizeWrapper(_ size: CGSize) {
        wrapper?.frame = CGRect(origin: .zero, size: size)
    }

    func unmount(from root: LoomRootLayer?) {
        guard let layer else { return }
        root?.pinned.remove(ObjectIdentifier(layer))
        (wrapper ?? glass.view).removeFromSuperview()
        layer.removeFromSuperlayer()
        if wrapper == nil {
            layer.mask = nil
            layer.cornerRadius = 0
            layer.masksToBounds = false
        }
        self.layer = nil
    }
}

extension LoomMaterialTemplates {
    static let side: CGFloat = LoomMaterialTemplatePlan.side
    static let kept: Set<String> = LoomMaterialTemplatePlan.keptFilters
    static var cache: [LoomMaterialKey: Data] = [:]
    static var fills: [LoomMaterialKey: CGColor] = [:]
    static var missing: Set<LoomMaterialKey> = []
    static var reduceTransparency: () -> Bool = { LoomPlatformView.input.reducesTransparency }

    static func data(_ key: LoomMaterialKey) -> Data? {
        if let d = cache[key] { return d }
        guard !key.reduced, !missing.contains(key) else { return nil }
        guard let data = capture(key) else {
            if missing.count >= 16 { missing.removeAll() }
            missing.insert(key)
            return nil
        }
        return data
    }

    static func fill(_ key: LoomMaterialKey) -> CGColor? {
        if let color = fills[key] { return color }
        return render(key) { (layer: CALayer?) -> CGColor? in
            guard let layer else { return nil }
            let space = LoomRasterSpace.sRGB
            var pixel = [UInt8](repeating: 0, count: 4)
            guard let ctx = CGContext(data: &pixel, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
            ctx.translateBy(x: -side / 2, y: -side / 2)
            layer.render(in: ctx)
            guard let srgb = LoomMaterialTemplatePlan.unpremultipliedOpaqueSRGB(r: pixel[0], g: pixel[1], b: pixel[2], a: pixel[3]) else { return nil }
            let color = CGColor(colorSpace: space, components: [srgb.red, srgb.green, srgb.blue, srgb.alpha])
            if let color {
                if fills.count >= 16 { fills.removeAll() }
                fills[key] = color
            }
            return color
        }
    }

    private static func render<T>(_ key: LoomMaterialKey, _ read: (CALayer?) -> T?) -> T? {
        LoomNativeCapture.render(material: key.material, dark: key.dark, behindWindow: key.behindWindow, inactive: key.inactive, side: side, read: read)
    }

    private static func capture(_ key: LoomMaterialKey) -> Data? {
        render(key) { (root: CALayer?) -> Data? in
            let backdrop = key.inactive ? nil : find(root)
            guard let part = key.captured(hasBackdrop: backdrop != nil) else { return nil }
            if part == .flatSublayers {
                guard let group = root?.sublayers?.first, let flat = group.sublayers?.filter({ type(of: $0) == CALayer.self }), !flat.isEmpty else { return nil }
                group.sublayers = flat
                return keep(group, key)
            }
            guard let backdrop else {
                guard let flat = root?.sublayers?.first else { return nil }
                return keep(flat, key)
            }
            if part == .wholeGroup, let group = backdrop.superlayer {
                return keep(group, key)
            }
            backdrop.filters = (backdrop.filters as? [NSObject])?.filter { kept.contains(String(describing: $0)) }
            backdrop.backgroundColor = nil
            backdrop.isOpaque = false
            backdrop.sublayers = nil
            backdrop.mask = nil
            return keep(backdrop, key)
        }
    }

    private static func keep(_ group: CALayer, _ key: LoomMaterialKey) -> Data? {
        group.removeFromSuperlayer()
        group.autoresizingMask = []
        for s in group.sublayers ?? [] { s.autoresizingMask = [] }
        guard let data = try? NSKeyedArchiver.archivedData(withRootObject: group, requiringSecureCoding: false) else { return nil }
        if cache.count >= 16 { cache.removeAll() }
        cache[key] = data
        return data
    }

    private static func find(_ l: CALayer?) -> CALayer? {
        guard let l = l else { return nil }
        if NSStringFromClass(type(of: l)) == "CABackdropLayer" { return l }
        for s in l.sublayers ?? [] { if let f = find(s) { return f } }
        return nil
    }

    static func captured(_ key: LoomMaterialKey) -> Bool {
        key.reduced ? fills[key] != nil : cache[key] != nil
    }

    static func clone(_ key: LoomMaterialKey) -> CALayer? {
        if key.reduced {
            guard let color = fill(key) else { return nil }
            let layer = LoomActionlessCALayer()
            layer.backgroundColor = color
            layer.isOpaque = true
            return layer
        }
        guard let d = data(key) else { return nil }
        let u = try? NSKeyedUnarchiver(forReadingFrom: d)
        u?.requiresSecureCoding = false
        return u?.decodeObject(forKey: NSKeyedArchiveRootObjectKey) as? CALayer
    }
}

public enum LoomMaterialWarmup {
    public static func warm(_ name: String, dark: Bool, behindWindow: Bool = false) {
        guard let material = LoomMaterialTemplates.material(name) else { return }
        _ = LoomMaterialTemplates.data(LoomMaterialKey(material: material, dark: dark, reduced: LoomMaterialTemplates.reduceTransparency(), behindWindow: behindWindow))
    }
}

final class LoomMaterial {
    let root = LoomActionlessCALayer()
    let tint = LoomActionlessCALayer()
    private(set) var key: LoomMaterialKey?
    private(set) var backdrop: CALayer?
    var variants: (active: UInt8, inactive: UInt8) = (0, 0)
    var followsWindow: Bool { variants.active != variants.inactive }
    var activeTint: CGColor?
    var inactiveTint: CGColor?
    private var host: CALayer?

    init() {
        root.anchorPoint = .zero
        root.masksToBounds = true
        tint.anchorPoint = .zero
        root.addSublayer(tint)
    }

    private var full: Bool { key?.keepsWholeView ?? false }

    func configure(key: LoomMaterialKey) {
        defer {
            let shown = key.inactive && LoomMaterialTemplates.captured(key) ? inactiveTint ?? activeTint : activeTint
            if tint.backgroundColor != shown { tint.backgroundColor = shown }
        }
        guard key != self.key else { return }
        self.key = key
        backdrop?.removeFromSuperlayer()
        var attempt = key
        var plan = key.inactive ? variants.inactive : variants.active
        while true {
            backdrop = LoomMaterialTemplates.clone(attempt)
            if backdrop != nil || plan == 0 { break }
            plan >>= 2
            attempt.inactive = plan & 1 != 0
            attempt.behindWindow = plan & 2 != 0
        }
        if let b = backdrop {
            b.delegate = LoomActionlessDelegate.shared
            b.autoresizingMask = []
            b.anchorPoint = .zero
            b.frame = root.bounds
            for s in full ? b.sublayers ?? [] : [] {
                s.delegate = LoomActionlessDelegate.shared
                s.anchorPoint = .zero
                s.frame = b.frame
            }
            (host ?? root).insertSublayer(b, at: 0)
        }
    }

    func setInactive(_ inactive: Bool) {
        guard followsWindow, var key, key.inactive != inactive else { return }
        key.inactive = inactive
        configure(key: key)
    }

    func layout(bounds: CGRect, radius: CGFloat, corners: CACornerMask, image: CGImage?) {
        root.cornerRadius = radius
        root.maskedCorners = corners
        if root.bounds != bounds {
            root.frame = bounds
            tint.frame = bounds
            backdrop?.frame = bounds
            if full { backdrop?.sublayers?.forEach { $0.frame = bounds } }
            host?.frame = bounds
            tint.mask?.frame = bounds
            host?.mask?.frame = bounds
        }
        guard let image else { return clearMask() }
        if let host {
            tint.mask?.contents = image
            host.mask?.contents = image
            return
        }
        let wrapper = LoomActionlessCALayer()
        wrapper.anchorPoint = .zero
        wrapper.frame = bounds
        root.insertSublayer(wrapper, below: tint)
        if let backdrop { wrapper.addSublayer(backdrop) }
        host = wrapper
        for layer in [tint, wrapper] {
            let mask = LoomActionlessCALayer()
            mask.anchorPoint = .zero
            mask.frame = bounds
            mask.contentsGravity = .resizeAspect
            mask.contents = image
            layer.mask = mask
        }
    }

    private func clearMask() {
        guard let host else { return }
        tint.mask = nil
        if let backdrop { root.insertSublayer(backdrop, at: 0) }
        host.removeFromSuperlayer()
        self.host = nil
    }

    func reset() {
        clearMask()
        variants = (0, 0)
        activeTint = nil
        inactiveTint = nil
        if root.maskedCorners != LoomCornerRadii.all { root.maskedCorners = LoomCornerRadii.all }
        root.removeFromSuperlayer()
        root.removeAllAnimations()
        tint.removeAllAnimations()
        backdrop?.removeAllAnimations()
    }
}

extension LoomPageLayers {
    func applyMaterial(_ l: LoomLayer, _ name: String, variants: (active: UInt8, inactive: UInt8), flags: UInt32, tint: CGColor?, radius: CGFloat, corners: CACornerMask, image: String) {
        guard let material = LoomMaterialTemplates.material(name) else {
            if let m = l.surface?.material { recycleMaterial(m) }
            l.surface?.material = nil
            return
        }
        let plan = windowInactive ? variants.inactive : variants.active
        let key = LoomMaterialKey(material: material, dark: flags & 1 != 0, reduced: LoomMaterialTemplates.reduceTransparency(),
                                  inactive: plan & 1 != 0, behindWindow: plan & 2 != 0)
        let surface = l.surfaceIfNeeded()
        let m = surface.material ?? materialPool[key]?.popLast() ?? LoomMaterial()
        if surface.material == nil {
            if materialPool[key]?.isEmpty == true { materialPool[key] = nil }
            surface.material = m
        }
        if m.root.superlayer !== l { l.insertSublayer(m.root, at: 0) }
        let followed = m.followsWindow
        m.variants = variants
        if m.followsWindow != followed {
            if m.followsWindow { followingMaterials.add(m) } else { followingMaterials.remove(m) }
        }
        m.activeTint = tint ?? LoomTheme.rgb(0, 0)
        m.inactiveTint = m.followsWindow && flags & 32 != 0 ? LoomTheme.rgb(0, 0) : nil
        m.configure(key: key)
        m.root.loomCopyCornerCurve(from: l)
        m.layout(bounds: CGRect(origin: .zero, size: l.bounds.size), radius: radius, corners: corners, image: image.isEmpty ? nil : theme.images?(image))
    }

    func setWindowInactive(_ inactive: Bool) {
        guard inactive != windowInactive else { return }
        windowInactive = inactive
        guard followingMaterials.count > 0 else { return }
        LoomLayerTransaction.begin(animated: false)
        for m in followingMaterials.allObjects { m.setInactive(inactive) }
        LoomLayerTransaction.commit()
    }

    func recycleMaterial(_ m: LoomMaterial) {
        followingMaterials.remove(m)
        m.reset()
        guard let key = m.key, (materialPool[key]?.count ?? 0) < 16 else { return }
        materialPool[key, default: []].append(m)
    }
}

enum LoomWindowActivity {
    static let shared = LoomWindowActivityObserver<AnyObject, LoomPlatformView>(
        windowOfView: { $0.owningWindow },
        changes: LoomNativeWindowChanges.names(key: .key, main: .main, application: .application, display: .display, occlusion: .occlusion,
                                               resignKey: .resignKey, resignActive: .resignActive)
    ) { host, change in
        if change != .display { (host as? LoomMacPageView)?.windowStateChanged(resigned: change == .resignKey || change == .resignActive) }
    }
}
