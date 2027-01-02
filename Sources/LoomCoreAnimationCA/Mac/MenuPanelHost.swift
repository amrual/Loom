import AppKit
import CLoomBridge
import LoomCore
import LoomGeometry

public final class LoomMenuPanel: LoomLayerSlot {
    public protocol Viewport { var menuVisibleFrame: CGRect { get } }
    public static let identifier = NSUserInterfaceItemIdentifier("loom.menu.panel")

    public typealias Backdrop = LoomMenuBackdrop
    public typealias Shadow = LoomMenuShadow

    public static let cornerRadius: CGFloat = LoomMenuSubtree.cornerRadius
    public static let appearScale: CGFloat = LoomMenuBubble.appearScale
    public static let submenuAppearScale: CGFloat = LoomMenuSubtree.submenuAppearScale
    public static let fadeDuration: Double = LoomMenuBubble.fadeDuration
    public static var motion: LoomMenuMotion?

    package static var dismissDuration: Double { motion?.hide ?? fadeDuration }
    package static var dismissTiming: CAMediaTimingFunction? { motion?.hide == nil ? nil : CAMediaTimingFunction(name: .linear) }

    package static func runDismiss(_ fade: () -> Void, completion: @escaping () -> Void) {
        NSAnimationContext.runAnimationGroup({ context in
            context.duration = dismissDuration
            if let timing = dismissTiming { context.timingFunction = timing }
            fade()
        }, completionHandler: completion)
    }

    public static var supportsGlass: Bool {
        glassClass != nil
    }

    private static var glassClass: NSView.Type? {
        #if arch(x86_64)
        return nil
        #else
        guard let cls = NSClassFromString("NSGlassEffectView") as? NSView.Type else { return nil }
        let setters = ["setStyle:", "setCornerRadius:", "setTintColor:", "setContentView:"]
        return setters.allSatisfy { cls.instancesRespond(to: NSSelectorFromString($0)) } ? cls : nil
        #endif
    }

    public let content: NSView
    public let radius: CGFloat
    private let effect: NSView?
    private let glassClip: NSView?
    private let fill = LoomLayerSlot(interactive: true).view
    private let contentHost: NSView?
    private let shadowLayer: LoomMenuShadowLayer?
    private let edges: [CALayer]
    private let dark: Bool
    private var limit: CGRect?

    public let backdrop: Backdrop
    public var materialView: NSView? { effect }
    public var moved: ((NSEvent) -> Void)? {
        get { slotView.pointerMoved }
        set { slotView.pointerMoved = newValue }
    }
    public var exited: ((NSEvent) -> Void)? {
        get { slotView.pointerExited }
        set { slotView.pointerExited = newValue }
    }
    public var frame: CGRect {
        get { view.frame }
        set { view.frame = newValue }
    }
    public var bounds: CGRect { view.bounds }
    public var layer: CALayer? { view.layer }
    public var window: NSWindow? { view.window }

    public var clipsContentHitsToReveal = false

    public var bodyRect: NSRect? { didSet { if oldValue != bodyRect { relayout() } } }
    public var backdropRect: NSRect? { didSet { if oldValue != backdropRect { relayout() } } }

    public init(content: NSView, backdrop: Backdrop, dark: Bool, fill color: CGColor, glassTint: CGColor? = nil, scale: CGFloat = 2, cornerRadius: CGFloat = LoomMenuPanel.cornerRadius, rim: Bool = true, shadow: Shadow? = .menu, glassHostsContent: Bool = true, rasterizesVeil: Bool = true) {
        (self.content, self.radius, self.dark) = (content, cornerRadius, dark)
        edges = rim ? [CALayer(), CALayer()] : []
        self.shadowLayer = shadow.map { LoomMenuShadowLayer(radius: $0.radius, opacity: $0.opacity, drop: $0.drop) }
        let glass = backdrop == .glass ? LoomMenuPanel.glassClass?.init(frame: .zero) : nil
        glass?.setValue(0, forKey: "style")
        glass?.setValue(cornerRadius, forKey: "cornerRadius")
        glass?.wantsLayer = true
        if let glassTint { glass?.setValue(glassTint.native, forKey: "tintColor") }
        self.backdrop = backdrop == .glass && glass == nil ? .blur : backdrop
        let appearance = NSAppearance.loom(dark: dark)
        switch self.backdrop {
        case .glass:
            effect = glass
        case .blur:
            let visual = NSVisualEffectView(frame: .zero)
            visual.wantsLayer = true
            visual.state = .active
            visual.blendingMode = .behindWindow
            visual.material = .menu
            visual.autoresizingMask = []
            effect = visual
        case .veil:
            effect = nil
        }
        effect?.appearance = appearance
        glassClip = glass != nil ? LoomLayerSlot(interactive: true).view : nil
        contentHost = glass != nil && glassHostsContent ? LoomLayerSlot(interactive: true).view : nil
        super.init(interactive: true)
        view.setAccessibilityElement(false)
        onResize = { [weak self] _ in self?.relayout() }
        slotView.route = { [weak self] hit, point in
            guard let self, self.clipsContentHitsToReveal, hit === self.content || hit.isDescendant(of: self.content) else { return hit }
            let local = self.view.convert(point, from: self.view.superview)
            if let limit = self.limit, !limit.contains(local) { return self.view }
            let mask = (self.content.layer?.mask).map { $0.presentation() ?? $0 }
            if LoomHitClip.contains(self.content.convert(local, from: self.view), in: mask?.frame ?? self.content.bounds, radius: mask?.cornerRadius ?? self.radius) { return hit }
            guard self.limit == nil else { return self.view }
            for sibling in self.view.subviews.reversed() where sibling !== self.content && !self.content.isDescendant(of: sibling) {
                if let fallback = sibling.hitTest(local) { return fallback }
            }
            return self.view
        }
        view.identifier = Self.identifier
        view.autoresizesSubviews = false
        fill.autoresizesSubviews = false
        glassClip?.autoresizesSubviews = false
        contentHost?.autoresizesSubviews = false
        fill.layer?.isOpaque = false
        fill.layer?.backgroundColor = color
        if let effect, let glassClip {
            glassClip.wantsLayer = true
            glassClip.layer?.masksToBounds = true
            glassClip.addSubview(effect)
            view.addSubview(glassClip)
        } else if let effect {
            view.addSubview(effect)
        }
        if let contentHost, let effect {
            contentHost.wantsLayer = true
            contentHost.addSubview(fill)
            contentHost.addSubview(content)
            effect.setValue(contentHost, forKey: "contentView")
        } else {
            view.addSubview(fill)
            view.addSubview(content)
        }
        guard let layer else { return }
        if let shadowLayer { layer.insertSublayer(shadowLayer, at: 0) }
        for edge in edges {
            edge.zPosition = 1
            layer.addSublayer(edge)
        }
        layer.isOpaque = false
        layer.shouldRasterize = backdrop == .veil && rasterizesVeil
        if glass == nil { layer.rasterizationScale = scale }
        for sub in [layer, glassClip?.layer, effect is NSVisualEffectView ? effect?.layer : nil, fill.layer, content.layer] + edges {
            sub?.cornerRadius = cornerRadius
            if #available(macOS 10.15, *) { sub?.cornerCurve = .continuous }
        }
        layer.masksToBounds = false
        view.clipsToBounds = false
        if effect is NSVisualEffectView { effect?.layer?.masksToBounds = true }
        if contentHost == nil {
            for sub in [fill.layer, content.layer] + edges { sub?.masksToBounds = true }
        }
        layer.backgroundColor = CGColor(gray: 0, alpha: 0.001)
    }

    private func relayout() {
        let layout = LoomMenuPanelLayout(bounds: bounds, body: bodyRect, collapsed: backdropRect, radius: radius, glass: glassClip != nil, hosts: contentHost != nil, dark: dark)
        limit = layout.limit
        glassClip?.frame = layout.backdrop.tokenRect
        effect?.frame = layout.effect.tokenRect
        contentHost?.frame = layout.host.tokenRect
        fill.frame = layout.content.tokenRect
        content.frame = layout.content.tokenRect
        LoomLayerTransaction.begin(animated: false)
        shadowLayer?.update(roundedRect: layout.shape.tokenRect, cornerRadius: radius)
        for (line, edge) in zip(edges, [layout.rim, layout.hairline]) {
            (line.frame, line.cornerRadius) = (edge.frame.tokenRect, edge.radius)
            (line.borderWidth, line.borderColor) = (edge.width, CGColor(gray: edge.gray, alpha: edge.alpha))
        }
        LoomLayerTransaction.commit()
    }

    public func animateReveal(_ track: LoomKeyframes, completion: (() -> Void)? = nil) {
        let options = LoomKeyframeMirrorOptions(maximumDuration: track.duration, maximumRepeats: 1)
        for case let part? in [content, glassClip == nil ? effect : nil] {
            part.applyKeyframes(track, options) { [weak part, done = part === content ? completion : nil] in
                part?.removeKeyframes()
                done?()
            }
        }
        guard glassClip != nil || !edges.isEmpty || shadowLayer != nil else { return }
        let shape = bodyRect ?? bounds
        guard let plan = LoomKeyframeMaskPlan(track, bounds: shape), let times = plan.samples["maskWidth"]?.keys else { return }
        let frames = times.map { plan.shown(at: $0).rect }, keys = times.map { NSNumber(value: $0) }
        func play(_ path: String, on layer: CALayer, _ value: (CGRect) -> Any) {
            layer.add(CAKeyframeAnimation(path, values: frames.map(value), times: keys, seconds: track.duration), forKey: "reveal." + path)
        }
        let glass = glassClip == nil ? nil : effect?.layer
        for part in [glassClip?.layer, glass].compactMap({ $0 }) + edges {
            let inset = (shape.width - part.frame.width) / 2
            play("bounds", on: part) { NSValue(rect: CGRect(origin: .zero, size: $0.insetBy(dx: inset, dy: inset).size)) }
            play("position", on: part) { [anchor = part.anchorPoint] rect in
                let box = rect.insetBy(dx: inset, dy: inset), origin = part === glass ? CGPoint.zero : box.origin
                return NSValue(point: CGPoint(x: origin.x + anchor.x * box.width, y: origin.y + anchor.y * box.height))
            }
        }
        shadowLayer?.unfold(in: shape, radius: radius, play: play)
    }

    public func animateShow(anchor: NSPoint, fromScale: CGFloat = LoomMenuPanel.appearScale) {
        guard let layer else { return }
        let motion = LoomMenuPanel.motion, shape = backdropRect ?? bounds
        let material = effect is NSVisualEffectView ? effect : nil
        var growth = LoomMenuGrowth(from: anchor, in: bounds, at: layer.anchorPoint, flipped: view.superview?.isFlipped ?? layer.isGeometryFlipped)
        (growth.scale, growth.radius, growth.glass) = (fromScale, layer.cornerRadius, backdrop == .glass)
        if let show = motion?.show { (growth.shape, growth.seconds) = (LoomControlRect(shape), show) }
        let player = LoomMenuPlayer(growth, motion?.reveal ?? [])
        guard player.grown.unfolds else {
            return player.grow(layer, parts: [material?.layer, fill.layer, content.layer, edges.first].compactMap { $0 }, hairline: edges.last)
        }
        var targets: [(layer: CALayer, size: CGSize, local: (CGRect) -> CGRect)] = [fill, content, material].compactMap { $0 }.compactMap { part in
            part.layer.map { ($0, part.bounds.size, { rect in part.convert(rect, from: self.view) }) }
        }
        targets += edges.map { edge in
            let frame = edge.frame
            return (edge, frame.size, { rect in rect.offsetBy(dx: -frame.minX, dy: -frame.minY) })
        }
        player.unfold(layer, shadow: shadowLayer, shape: shape, radius: radius, fill: fill.layer?.backgroundColor, targets: targets)
    }
}

public final class LoomMenuSurface {
    public static let inset = LoomMenuPlacement.inset
    public let panel: LoomMenuPanel
    package let slot = LoomLayerSlot(interactive: true)

    public init(panel: LoomMenuPanel) {
        self.panel = panel
        slot.view.layer?.isOpaque = false
        slot.view.layer?.masksToBounds = false
        slot.view.autoresizesSubviews = false
        slot.view.addSubview(panel.view)
        slot.onResize = { [weak panel] size in
            panel?.frame = LoomMenuPlacement.panelFrame(in: size)
        }
        slot.passThroughBackground = true
    }

    public var frame: CGRect {
        get { slot.view.frame }
        set { slot.view.frame = newValue }
    }

    package func dismiss(completion: @escaping () -> Void) {
        slot.ignoreHits = true
        LoomMenuPanel.runDismiss({ slot.view.animator().alphaValue = 0 }) {
            self.slot.view.removeFromSuperview()
            completion()
        }
    }
}

extension LoomMenuSurface {
    package convenience init(content: NSView, style: (backdrop: LoomMenuPanel.Backdrop, dark: Bool, fill: CGColor, radius: CGFloat, rim: Bool), size: CGSize, scale: CGFloat) {
        content.setAccessibilityRole(.menu)
        let panel = LoomMenuPanel(content: content, backdrop: style.backdrop, dark: style.dark, fill: style.fill, scale: scale, cornerRadius: style.radius, rim: style.rim,
                                  shadow: style.backdrop == .glass && LoomMenuPanel.supportsGlass ? .glassMenu : .menu)
        self.init(panel: panel)
        frame = CGRect(origin: .zero, size: LoomMenuPlacement.surfaceSize(content: size))
        panel.view.addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseMoved, .mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: panel.view, userInfo: nil))
    }

    package func contains(_ screenPoint: CGPoint) -> Bool {
        panel.bounds.contains(panel.view.point(fromScreen: screenPoint))
    }

    package func fadeIn() {
        panel.layer?.add(CABasicAnimation("opacity", from: LoomMenuBubble.fadeStart, to: 1, seconds: LoomMenuBubble.fadeDuration, curve: .init(name: .easeOut)), forKey: "opacity")
    }
}

public final class LoomMenuWindow: NSPanel {
    private weak var previousMain: NSWindow?
    private var tookMain = false
    private weak var dismissalOwner: NSWindow?
    private weak var topPanel: NSView?

    public override var canBecomeKey: Bool { false }
    public override var canBecomeMain: Bool { true }

    package func show(asMain: Bool, currentMain: NSWindow? = NSApp.mainWindow) {
        if asMain { previousMain = currentMain }
        orderFront(nil)
        if asMain {
            tookMain = true
            makeMain()
        }
    }

    package func dismiss(over owner: LoomHostWindow?, animated: Bool) {
        ignoresMouseEvents = true
        dismissalOwner = owner as? NSWindow
        guard animated else { return finishDismissal() }
        if screen == nil { return DispatchQueue.main.asyncAfter(deadline: .now() + LoomMenuPanel.dismissDuration) { self.finishDismissal() } }
        LoomMenuPanel.runDismiss({ animator().alphaValue = 0 }) { self.finishDismissal() }
    }

    package func finishDismissal(active: Bool = NSApp.isActive, currentMain: NSWindow? = NSApp.mainWindow, key: NSWindow? = NSApp.keyWindow) {
        if tookMain, active, currentMain === self || currentMain?.isVisible != true {
            [previousMain, key].compactMap { $0 }.first { $0 !== self && $0.isVisible && $0.canBecomeMain }?.makeMain()
        }
        tookMain = false
        (previousMain, dismissalOwner) = (nil, nil)
        orderOut(nil)
        contentView = nil
    }

    package static func finishDismissals(over owner: LoomHostWindow) {
        for case let window as LoomMenuWindow in NSApp.windows where window.dismissalOwner === owner {
            window.finishDismissal()
        }
    }

    package convenience init(over parent: LoomHostWindow?, dark: Bool) {
        self.init(contentRect: .zero, styleMask: [.borderless, .nonactivatingPanel], backing: .buffered, defer: false)
        isReleasedWhenClosed = false
        level = max(.popUpMenu, (parent as? NSWindow)?.level ?? .popUpMenu)
        backgroundColor = .clear
        isOpaque = false
        hasShadow = false
        becomesKeyOnlyIfNeeded = true
        hidesOnDeactivate = false
        animationBehavior = .none
        colorSpace = (parent as? NSWindow)?.colorSpace ?? .sRGB
        appearance = NSAppearance.loom(dark: dark)
        let content = NSView(frame: .zero)
        content.autoresizesSubviews = false
        content.wantsLayer = true
        content.layer?.isOpaque = false
        contentView = content
    }

    package func add(_ surface: LoomMenuSurface) {
        contentView?.addSubview(surface.slot.view)
    }

    package func fit() {
        guard let content = contentView else { return }
        let views = content.subviews.map { (view: $0, frame: convertToScreen($0.frame)) }
        let room = -LoomMenuPlacement.shadowInset, fitted = views.reduce(CGRect.null) { $0.union($1.frame) }.insetBy(dx: room, dy: room).integral
        guard !fitted.isNull, frame != fitted else { return }
        setFrame(fitted, display: false)
        for (view, rect) in views {
            view.frame = convertFromScreen(rect)
        }
    }

    package func addTopPanel(_ panel: LoomHost, frame: CGRect, content: CGRect, below surface: LoomMenuSurface) {
        guard let view = panel as? NSView else { return }
        let container = NSView(frame: convertFromScreen(frame))
        container.wantsLayer = true
        container.layer?.isOpaque = false
        view.removeFromSuperview()
        view.frame = content
        container.addSubview(view)
        contentView?.addSubview(container, positioned: .below, relativeTo: surface.slot.view)
        topPanel = container
    }

    package func moveTopPanel(to frame: CGRect) {
        topPanel?.frame = convertFromScreen(frame)
    }

    package func showTopPanel(from anchor: CGPoint) {
        guard let topPanel, let layer = topPanel.layer else { return }
        let growth = LoomMenuGrowth(from: anchor, in: topPanel.bounds, at: layer.anchorPoint, flipped: topPanel.superview?.isFlipped ?? false, strip: true)
        LoomMenuPlayer(growth).grow(layer, scale: "transform", opacity: "opacity")
    }

    package func isTopPanel(_ event: LoomInputEvent, view: LoomHost?) -> Bool {
        guard let view = view as? NSView, event.eventWindow === self else { return false }
        return contentView?.hitTest(event.locationInWindow)?.isDescendant(of: view) ?? false
    }

    package func takes(_ event: LoomInputEvent) -> Bool { event.eventWindow === self }

    package func route(_ event: LoomInputEvent) -> LoomInputEvent? {
        guard let event = event as? NSEvent, event.window === self, let content = contentView else { return event }
        switch event.type {
        case .leftMouseDown, .leftMouseUp, .rightMouseDown, .rightMouseUp, .otherMouseDown, .scrollWheel, .mouseMoved:
            if let hit = content.hitTest(event.locationInWindow), hit !== content, hit !== topPanel { return event }
        default:
            return event
        }
        let point = convertPoint(toScreen: event.locationInWindow)
        let number = NSWindow.windowNumber(at: point, belowWindowWithWindowNumber: windowNumber)
        guard let window = NSApp.window(withWindowNumber: number) else { return nil }
        let wheel = event.type == .scrollWheel
        let moved = wheel || event.type == .mouseMoved
        let mouse = NSEvent.mouseEvent(with: wheel ? .mouseMoved : event.type, location: window.convertPoint(fromScreen: point),
            modifierFlags: event.modifierFlags, timestamp: event.timestamp, windowNumber: number, context: nil,
            eventNumber: moved ? 0 : event.eventNumber, clickCount: moved ? 0 : event.clickCount, pressure: moved ? 0 : event.pressure)
        guard wheel else { return mouse }
        guard let source = event.cgEvent, let target = mouse?.cgEvent else { return nil }
        target.type = .scrollWheel
        for field: CGEventField in [.scrollWheelEventDeltaAxis1, .scrollWheelEventDeltaAxis2, .scrollWheelEventDeltaAxis3,
                                    .scrollWheelEventPointDeltaAxis1, .scrollWheelEventPointDeltaAxis2, .scrollWheelEventPointDeltaAxis3,
                                    .scrollWheelEventIsContinuous, .scrollWheelEventScrollPhase, .scrollWheelEventMomentumPhase, .scrollWheelEventScrollCount] {
            target.setIntegerValueField(field, value: source.getIntegerValueField(field))
        }
        for field: CGEventField in [.scrollWheelEventFixedPtDeltaAxis1, .scrollWheelEventFixedPtDeltaAxis2, .scrollWheelEventFixedPtDeltaAxis3] {
            target.setDoubleValueField(field, value: source.getDoubleValueField(field))
        }
        return NSEvent(cgEvent: target)
    }
}

package struct LoomMenuScreen {
    package let visibleFrame: CGRect, scale: CGFloat
    package static let overlay = false
    static func of(_ screen: NSScreen) -> Self { Self(visibleFrame: screen.visibleFrame, scale: screen.backingScaleFactor) }
    package static var main: LoomMenuScreen? { NSScreen.main.map(of) }
    package static var pointer: CGPoint { NSEvent.mouseLocation }
}

extension LoomHostWindow {
    package var menuScreen: LoomMenuScreen? {
        if let screen = (self as? NSWindow)?.screen { return .of(screen) }
        return (self as? LoomMenuPanel.Viewport).map { LoomMenuScreen(visibleFrame: $0.menuVisibleFrame, scale: backingScaleFactor) }
    }
    package var menuFrame: CGRect { frame }
    package func menuPoint(_ point: CGPoint) -> CGPoint { convertPoint(toScreen: point) }
    package var fillsScreen: Bool { (self as? NSWindow)?.styleMask.contains(.fullScreen) == true }
}

extension LoomHost {
    package var owningWindow: LoomHostWindow? { (self as? NSView)?.window }

    package var screenFrame: CGRect? {
        guard let view = self as? NSView, let window = view.window, let superview = view.superview else { return nil }
        return window.convertToScreen(superview.convert(view.frame, to: nil))
    }

    package func screenRect(_ rect: CGRect) -> CGRect {
        guard let view = self as? NSView, let window = view.window else { return rect }
        return window.convertToScreen(view.convert(rect, to: nil))
    }

    package func windowScreenRect(_ rect: CGRect) -> CGRect { screenRect(rect) }

    package func point(fromScreen point: CGPoint) -> CGPoint {
        guard let view = self as? NSView, let window = view.window else { return point }
        return view.convert(window.convertPoint(fromScreen: point), from: nil)
    }

    package func isInside(_ host: LoomHost) -> Bool {
        guard let view = self as? NSView, let other = host as? NSView else { return false }
        return view.isDescendant(of: other)
    }
}

package final class LoomMenuMonitor: LoomEventMonitor {
    private var attachment: NSKeyValueObservation?
    private var events: Any?
    private var observers: [NSObjectProtocol] = []
    private weak var parent: NSWindow?
    private let enablesMoves: Bool

    package init(over parent: LoomHostWindow?, source: LoomHost?, crossings: Bool, owns: @escaping (LoomHostWindow) -> Bool, handle: @escaping (LoomInputEvent) -> LoomInputEvent?,
                 sourceMoved: @escaping () -> Void, closeAll: @escaping () -> Void, close: @escaping () -> Void) {
        let parent = parent as? NSWindow
        self.parent = parent
        enablesMoves = parent?.acceptsMouseMovedEvents == false
        if enablesMoves { parent?.acceptsMouseMovedEvents = true }
        var mask: NSEvent.EventTypeMask = [.keyDown, .leftMouseDown, .leftMouseUp, .rightMouseDown, .rightMouseUp, .otherMouseDown, .mouseMoved, .scrollWheel]
        if crossings { mask.formUnion([.mouseEntered, .mouseExited]) }
        attachment = source?.appKitView?.observe(\.window, options: [.new]) { _, _ in sourceMoved() }
        events = NSEvent.addLocalMonitorForEvents(matching: mask) { handle($0) as? NSEvent }
        let center = NotificationCenter.default
        if let parent {
            let origin = parent.frame.origin
            observers.append(center.addObserver(forName: NSWindow.didMoveNotification, object: parent, queue: .main) { [weak parent] _ in
                if let parent, parent.frame.origin != origin { closeAll() }
            })
            observers.append(center.addObserver(forName: NSWindow.didResignKeyNotification, object: parent, queue: .main) { _ in
                if NSApp.keyWindow.map(owns) != true { closeAll() }
            })
            observers.append(center.addObserver(forName: NSWindow.willCloseNotification, object: parent, queue: .main) { _ in close() })
        }
        observers.append(center.addObserver(forName: NSApplication.didResignActiveNotification, object: nil, queue: .main) { _ in closeAll() })
    }

    package func cancel() {
        if let events { NSEvent.removeMonitor(events) }
        events = nil; attachment = nil
        observers.forEach(NotificationCenter.default.removeObserver)
        observers = []
        if enablesMoves { parent?.acceptsMouseMovedEvents = false }
        parent = nil
    }

    deinit { cancel() }

    package static func followPress(_ event: LoomInputEvent, _ decide: @escaping (_ sameButton: Bool, _ drag: Bool, _ up: Bool) -> (swallows: Bool, ends: Bool)) {
        guard let button = (event as? NSEvent)?.buttonNumber else { return }
        var monitor: Any?
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.leftMouseDown, .rightMouseDown, .otherMouseDown, .leftMouseUp, .rightMouseUp, .otherMouseUp, .leftMouseDragged, .rightMouseDragged, .otherMouseDragged]) { next in
            let decision = decide(next.buttonNumber == button,
                                  [.leftMouseDragged, .rightMouseDragged, .otherMouseDragged].contains(next.type),
                                  [.leftMouseUp, .rightMouseUp, .otherMouseUp].contains(next.type))
            if decision.ends {
                if let monitor { NSEvent.removeMonitor(monitor) }
                monitor = nil
            }
            return decision.swallows ? nil : next
        }
    }
}

public final class LoomMenuShadowLayer: CALayer {
    public static let inset = LoomMenuPlacement.shadowInset

    private let shadow = CALayer()
    private let cutout = CAShapeLayer()

    public init(radius: CGFloat, opacity: Float, drop: CGFloat = 0) {
        super.init()
        shadow.shadowColor = CGColor(gray: 0, alpha: 1)
        shadow.shadowOpacity = opacity
        shadow.shadowRadius = radius
        shadow.shadowOffset = CGSize(width: 0, height: drop)
        cutout.fillRule = .evenOdd
        mask = cutout
        addSublayer(shadow)
    }

    public override init(layer: Any) {
        super.init(layer: layer)
    }

    public required init?(coder: NSCoder) { nil }

    func unfold(in shape: CGRect, radius: CGFloat, play: (String, CALayer, (CGRect) -> Any) -> Void) {
        let outline = { (frame: CGRect) in CGPath.rounded(frame.offsetBy(dx: -shape.minX, dy: -shape.minY), radius) }
        let area = cutout.bounds, origin = shadow.frame.origin
        play("shadowPath", shadow, outline)
        play("path", cutout) { frame in
            let path = CGMutablePath()
            path.addRect(area)
            path.addPath(outline(frame), transform: CGAffineTransform(translationX: origin.x, y: origin.y))
            return path
        }
    }

    public func update(roundedRect shape: CGRect, cornerRadius: CGFloat) {
        update(shape: .rounded(shape, cornerRadius), in: shape)
    }

    public func update(shape: CGPath, in bounds: CGRect) {
        let inset = LoomMenuShadowLayer.inset
        LoomLayerTransaction.begin(animated: false)
        frame = bounds.insetBy(dx: -inset, dy: -inset)
        cutout.frame = self.bounds
        let path = CGMutablePath()
        path.addRect(self.bounds)
        path.addPath(shape, transform: CGAffineTransform(translationX: inset - bounds.minX, y: inset - bounds.minY))
        cutout.path = path
        shadow.frame = CGRect(x: inset, y: inset, width: bounds.width, height: bounds.height)
        shadow.shadowPath = shape.copy(using: [CGAffineTransform(translationX: -bounds.minX, y: -bounds.minY)])
        LoomLayerTransaction.commit()
    }
}

private extension CGPath {
    static func rounded(_ rect: CGRect, _ radius: CGFloat) -> CGPath {
        let corner = min(radius, rect.width / 2, rect.height / 2)
        return CGPath(roundedRect: rect, cornerWidth: corner, cornerHeight: corner, transform: nil)
    }
}

private struct LoomMenuPlayer {
    let grown: LoomMenuGrown
    private let frames: [LoomMenuFrame], times: [NSNumber]

    init(_ growth: LoomMenuGrowth, _ reveal: [UInt8] = []) {
        let (grown, frames) = growth.frames(reveal)
        (self.grown, self.frames, times) = (grown, frames, frames.map { NSNumber(value: $0.fraction) })
    }

    private func play(_ path: String, on layer: CALayer, as key: String, _ value: (LoomMenuFrame) -> Any) {
        let animation = CAKeyframeAnimation(path, values: frames.map(value), times: times, seconds: grown.seconds)
        animation.fillMode = .forwards
        layer.add(animation, forKey: key)
    }

    func grow(_ layer: CALayer, scale: String = "bubbleScale", opacity: String = "bubbleAlpha", parts: [CALayer] = [], hairline: CALayer? = nil) {
        LoomLayerTransaction.begin(animated: false)
        defer { LoomLayerTransaction.commit() }
        play("transform", on: layer, as: scale) { NSValue(caTransform3D: LoomPluginLayerPose.scale(x: $0.scale, y: $0.scale, movedBy: CGPoint(x: $0.x, y: $0.y))) }
        play("opacity", on: layer, as: opacity) { NSNumber(value: $0.opacity) }
        guard grown.morphs else { return }
        let corners = CAKeyframeAnimation("cornerRadius", values: frames.map { NSNumber(value: $0.radius) }, times: times, seconds: grown.seconds)
        corners.fillMode = .forwards
        layer.add(corners, forKey: "bubbleCorner")
        for part in parts {
            part.cornerRadius = layer.cornerRadius
            part.add(corners, forKey: "bubbleCorner")
        }
        if let hairline { play("cornerRadius", on: hairline, as: "bubbleCorner") { NSNumber(value: $0.outer) } }
    }

    func unfold(_ layer: CALayer, shadow: LoomMenuShadowLayer?, shape: CGRect, radius: CGFloat, fill: CGColor?, targets: [(layer: CALayer, size: CGSize, local: (CGRect) -> CGRect)]) {
        guard let last = frames.last else { return }
        var targets = targets, masks: [(CALayer, CAShapeLayer)] = [], veil: CAGradientLayer?
        LoomLayerTransaction.begin(animated: false)
        if grown.band > 0, let fill {
            let gradient = CAGradientLayer()
            gradient.frame = shape
            gradient.colors = [fill.copy(alpha: 0) ?? fill, fill]
            (gradient.startPoint, gradient.endPoint) = (CGPoint(x: 0.5, y: last.fadeStart), CGPoint(x: 0.5, y: last.fadeEnd))
            play("startPoint", on: gradient, as: "unfoldFade") { NSValue(point: CGPoint(x: 0.5, y: $0.fadeStart)) }
            play("endPoint", on: gradient, as: "unfoldFadeEnd") { NSValue(point: CGPoint(x: 0.5, y: $0.fadeEnd)) }
            layer.addSublayer(gradient)
            targets.append((gradient, shape.size, { $0.offsetBy(dx: -shape.minX, dy: -shape.minY) }))
            veil = gradient
        }
        CATransaction.setCompletionBlock {
            veil?.removeFromSuperlayer()
            for (target, mask) in masks where target.mask === mask { target.mask = nil }
        }
        for (target, size, local) in targets where target.mask == nil {
            let mask = CAShapeLayer()
            mask.frame = CGRect(origin: .zero, size: size)
            mask.fillColor = CGColor(gray: 0, alpha: 1)
            mask.path = .rounded(local(last.rect.tokenRect), radius)
            play("path", on: mask, as: "unfold") { CGPath.rounded(local($0.rect.tokenRect), radius) }
            target.mask = mask
            masks.append((target, mask))
        }
        play("opacity", on: layer, as: "bubbleAlpha") { NSNumber(value: $0.opacity) }
        shadow?.unfold(in: shape, radius: radius) { path, target, outline in
            self.play(path, on: target, as: "unfold") { outline($0.rect.tokenRect) }
        }
        LoomLayerTransaction.commit()
    }
}
