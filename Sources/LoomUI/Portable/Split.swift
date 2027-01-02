import CLoomBridge
import Foundation
import LoomApp; import LoomBridge
import LoomCore
import LoomNavigation

private extension LoomSplitInsets {
    init(_ insets: NSEdgeInsets) {
        self.init(top: insets.top, leading: insets.left, bottom: insets.bottom, trailing: insets.right, is_live: true)
    }
}

private extension CGRect {
    init(_ rect: LoomControlRect) { self.init(x: rect.x, y: rect.y, width: rect.width, height: rect.height) }
}

public final class LoomSplit {
    struct Entry {
        weak var pane: LoomSplitPane?
        let id: UInt64
        var slot: String { "pane:\(id)" }
    }

    private struct Docked {
        let pane: LoomSplitPane
        weak var owner: LoomSplitTrailingOwner?
    }

    public let view: LoomChromePage
    public var changed: (LoomSplitState) -> Void = { _ in }
    public var resized: (CGFloat) -> Void = { _ in }
    public var canFold: () -> Bool = { false }
    public var columnMinimums: (list: CGFloat, content: CGFloat)?
    public var mustMinimisize = false
    public var canChangeState = true
    public var listTrails = false { didSet { if oldValue != listTrails { needsLayout = true } } }
    public var collapseToSingle = false { didSet { if oldValue != collapseToSingle { needsLayout = true } } }

    public var wallpaper: LoomWallpaperMode? {
        get { view.theme.wallpaper }
        set {
            #if LOOM_PORTABLE
            if view.theme.wallpaper != newValue { view.theme.wallpaper = newValue }
            #else
            if view.theme.wallpaper != newValue {
                var theme = view.theme
                theme.wallpaper = newValue
                view.replaceTheme(theme)
            }
            #endif
            render()
        }
    }

    public var wallpaperPhase = 0 { didSet { if oldValue != wallpaperPhase { render() } } }
    public var wallpaperInverted = false { didSet { if oldValue != wallpaperInverted { render() } } }

    public var frame: CGRect {
        get { view.frame }
        set { view.frame = newValue }
    }

    public var bounds: CGRect { view.bounds }

    public var needsLayout: Bool {
        get { view.needsLayout }
        set {
            if newValue { laidOutForFrame = false }
            view.needsLayout = newValue
        }
    }

    public var layoutTokens: [String: Int] = [:] {
        didSet { if layoutTokens != oldValue { tokensChanged = true; needsLayout = true } }
    }
    private var tokensChanged = false

    private var split: LoomBridgeObject?
    private var laidOutForFrame = false
    private var isRendering = false, isStepping = false
    private var shownWallpaper = Value.null
    private(set) var entries: [Entry] = []
    private var docked: [UInt64: Docked] = [:]
    private var names: UInt64 = 0
    private var plan = LoomSplitPlan()
    private var acts: [LoomSplitAct] = []
    private weak var trailingPage: LoomChromePage?
    private weak var trailingOwner: LoomSplitTrailingOwner?
    private var trailingFocus: LoomFocusReturn?
    let host = Host()
    var clockNow: (() -> TimeInterval)?

    public init(frame frameRect: CGRect) {
#if LOOM_PORTABLE
        view = LoomView(document: LoomPlans.split, frame: frameRect, media: { [weak host] element, _ in host?.split?.slot(element.style.image) }, trust: .app)
#else
        view = LoomMacPageView.chrome(LoomPlans.split, context: LoomUIContext(theme: .light, localize: { $0 }), frame: frameRect, media: { [weak host] element, _ in host?.split?.slot(element.style.image) })
#endif
        host.split = self
        _ = look()
        configureHost()
        view.onHostLayout = { [weak self] in
            guard let self, !self.isRendering else { return }
            if self.laidOutForFrame {
                self.laidOutForFrame = false
                return
            }
            self.layout()
        }
        view.onFrameSizeChange = { [weak self] _, _ in
            guard let self else { return }
            self.layout()
            self.laidOutForFrame = true
        }
        view.onEmit = { [weak self] name, arguments in self?.handle(name, arguments) }
        LoomPlatformView.liveSplits.insert(self)
    }

    private func ask(_ kind: UInt32, _ pane: UInt64 = 0, insets: Bool = false, _ fill: (inout LoomSplitAsk) -> Void = { _ in }) -> [LoomSplitAct] {
        var ask = LoomSplitAsk()
        (ask.kind, ask.pane) = (kind, pane)
        fill(&ask)
        let host = LoomSplitHost(
            width: frame.width, height: frame.height, now: clockNow?() ?? .nan,
            list_minimum: Double(columnMinimums?.list ?? 0), content_minimum: Double(columnMinimums?.content ?? 0),
            folds: mustMinimisize, changes: canChangeState,
            hides_list: collapseToSingle, list_trails: listTrails, right_to_left: rightToLeft, resizes: view.inLiveResize,
            reduces_motion: Host.reducesMotion, has_window: window != nil, is_shown: animationsVisible, awaits_layout: needsLayout, has_owner: trailingOwner != nil,
            dock_insets: docked[plan.docked].map { LoomSplitInsets($0.pane.splitPaneInsets) } ?? LoomSplitInsets())
        let panes = insets ? entries.map { $0.pane.map { LoomSplitInsets($0.splitPaneInsets) } ?? LoomSplitInsets() } : []
        return withExtendedLifetime(split) {
            let tokens = tokensChanged ? layoutTokens : [:], names = tokens.keys.flatMap(\.utf8)
            plan = loom_split_tell(split?.id ?? 0, view.runtime.handle?.id ?? 0, host, ask, panes, panes.count,
                                   tokensChanged, names, names.count, tokens.keys.map(\.utf8.count), tokens.values.map(Double.init), tokens.count)
            tokensChanged = false
            if plan.state.id != 0 { split = try? LoomBridgeObject(plan.state) }
            guard plan.acts.length > 0, var reader = (try? plan.acts.bytes()).map({ LoomRustReader($0) }) else { return [] }
            return reader.items(minimum: 59) { r in
                guard let kind = r.byte(), let phase = r.byte(), let flags = r.byte(), let pane = r.integer(8),
                      let frame = r.rect(), let leading = r.double(), let trailing = r.double() else { return nil }
                return LoomSplitAct(frame: LoomControlRect(frame), leading: leading, trailing: trailing, pane: pane, kind: UInt32(kind), phase: phase,
                                    animated: flags & 1 != 0, is_on: flags & 2 != 0, leaves: flags & 4 != 0, silent: flags & 8 != 0,
                                    is_current: flags & 16 != 0, empties: flags & 32 != 0, docks: flags & 64 != 0)
            } ?? []
        }
    }

    private func look() -> LoomSplitPlan {
        acts += ask(LOOM_SPLIT_ASK_LOOK, insets: true)
        return plan
    }

    private func tell(_ kind: UInt32, _ pane: UInt64 = 0, insets: Bool = false, _ fill: (inout LoomSplitAsk) -> Void = { _ in }) {
        acts += ask(kind, pane, insets: insets, fill)
        carry()
    }

    public var isAutoMinimisize: Bool { plan.is_automatic }
    public var isFolding: Bool { plan.is_folding }
    public var fixedPaneCount: Int { look().has_accessory ? 1 : 0 }
    var isAnimating: Bool { plan.is_animating }
    var runs: Bool { plan.runs }
    var isHandleActive: Bool { plan.has_handle }
    var handleFrame: CGRect { CGRect(plan.handle) }
    var trailingSlot: CGRect? { plan.has_slot ? CGRect(plan.slot) : nil }
    var backdropFrame: CGRect? { plan.has_backdrop ? CGRect(plan.backdrop) : nil }

    public var state: LoomSplitState {
        get { LoomSplitState(rawValue: Int(plan.mode)) ?? .none }
        set { tell(LOOM_SPLIT_ASK_MODE) { $0.mode = Int64(newValue.rawValue) } }
    }

    public var panes: [LoomSplitPane] {
        let panes = entries.compactMap(\.pane)
        guard let docked = docked[plan.docked]?.pane, !panes.contains(where: { $0 === docked }) else { return panes }
        return panes + [docked]
    }

    private func carry() {
        while let act = acts.first {
            guard !isStepping || act.kind != LOOM_SPLIT_DRAW else { return DispatchQueue.main.async { [weak self] in self?.carry() } }
            carry(acts.removeFirst())
        }
    }

    private func carry(_ act: LoomSplitAct) {
        let pane = docked[act.pane]?.pane
        switch act.kind {
        case LOOM_SPLIT_NOTICE:
            changed(state)
            if act.phase > 0 { tell(LOOM_SPLIT_ASK_LAYOUT, insets: true) { $0.phase = act.phase } }
        case LOOM_SPLIT_LAYOUT: needsLayout = true
        case LOOM_SPLIT_BEGIN_RESIZE: host.beginHandleLiveResize(in: view)
        case LOOM_SPLIT_END_RESIZE: host.endHandleLiveResize(windowResizes: view.inLiveResize)
        case LOOM_SPLIT_OWN: own(docked[act.pane]?.owner)
        case LOOM_SPLIT_WILL_APPEAR: pane?.splitPaneWillAppear(act.animated)
        case LOOM_SPLIT_DID_APPEAR: pane?.splitPaneDidAppear(act.animated)
        case LOOM_SPLIT_WILL_DISAPPEAR: pane?.splitPaneWillDisappear(act.animated)
        case LOOM_SPLIT_DID_DISAPPEAR: pane?.splitPaneDidDisappear(act.animated)
        case LOOM_SPLIT_UNMOUNT: if let pane, inTrailing(pane) { unmount(pane, act) }
        case LOOM_SPLIT_RAISE: if let pane { raise(pane) }
        case LOOM_SPLIT_RESUME: acts += ask(LOOM_SPLIT_ASK_RESUME) { $0.docked = facts }
        case LOOM_SPLIT_SHIFT: if let pane, inTrailing(pane) { place(pane.splitPaneView, CGRect(act.frame)) }
        case LOOM_SPLIT_HOST:
            trailingPage = trailingOwner?.splitTrailingHost(reservedWidth: act.is_on ? act.leading : nil)
            if act.is_on, act.docks, trailingPage == nil { _ = trailingOwner?.splitTrailingHost(reservedWidth: nil) }
        case LOOM_SPLIT_SLOT: entries.first { $0.id == act.pane }?.pane?.splitPaneSetSlot(leading: act.leading, trailing: act.trailing, relayout: act.is_on)
        case LOOM_SPLIT_OVERLAY: pane?.splitPaneSetOverlayMode(act.is_on)
        case LOOM_SPLIT_DOCK: if let pane { dock(pane) }
        case LOOM_SPLIT_DRAW: draw()
        case LOOM_SPLIT_HOLD:
            host.trailingContainer.autoresizingMask = rightToLeft ? [.maxXMargin, .height] : [.minXMargin, .height]
            place(host.trailingContainer, CGRect(act.frame))
            guard let trailingPage, host.trailingContainer.superview !== trailingPage else { return }
            host.trailingContainer.removeFromSuperview()
            trailingPage.addSubview(host.trailingContainer)
        case LOOM_SPLIT_MOUNT: if let pane { mount(pane, CGRect(act.frame)) }
        case LOOM_SPLIT_CURSOR: showResizeCursor()
        case LOOM_SPLIT_RESIZE: resized(act.leading)
        case LOOM_SPLIT_FOLD: slide(animated: true, folds: true) { fold(act.is_on) }
        case LOOM_SPLIT_FORGET: docked[act.pane] = nil
        default: break
        }
    }

    private func render() { if shownWallpaper != wallpaperValue { draw() } }

    private var wallpaperValue: Value { view.theme.wallpaper == nil ? .null : .record(["phase": .int(wallpaperPhase), "invert": .bool(wallpaperInverted)]) }

    private func draw() {
        shownWallpaper = wallpaperValue
        view.runtime.set("wallpaper", shownWallpaper)
        let waits = view.needsLayout
        isRendering = true
        view.updateNow()
        isRendering = false
        if waits { view.needsLayout = true }
    }

    public func insert(pane: LoomSplitPane, min: CGFloat, max: CGFloat = .greatestFiniteMagnitude, at index: Int = .max) {
        let insets = pane.splitPaneInsets, index = Swift.max(0, Swift.min(index, entries.count))
        pane.splitPanePrepare(frame: CGRect(x: insets.left, y: insets.top, width: Swift.max(0, min - insets.left - insets.right), height: Swift.max(0, frame.height - insets.top - insets.bottom)))
        names += 1
        entries.insert(Entry(pane: pane, id: names), at: index)
        tell(LOOM_SPLIT_ASK_INSERT, names) {
            ($0.index, $0.min, $0.max, $0.frame) = (index, min, max, LoomControlRect(pane.splitPaneView.frame))
        }
        pane.splitPaneWillAppear(false)
        LoomPlatformView.windowBridge.keepingFront(index < entries.count - 1 ? view.window : nil) { pane.splitPaneDidAppear(false) }
        needsLayout = true
    }

    public func remove(pane: LoomSplitPane) {
        pane.splitPaneWillDisappear(false)
        if let index = entries.firstIndex(where: { $0.pane === pane }) { tell(LOOM_SPLIT_ASK_REMOVE, entries.remove(at: index).id) }
        pane.splitPaneDidDisappear(false)
        needsLayout = true
    }

    public func contains(pane: LoomSplitPane) -> Bool { entries.contains { $0.pane === pane } }

    private func change(_ pane: LoomSplitPane, _ fill: (inout LoomSplitAsk) -> Void) {
        if let entry = entries.first(where: { $0.pane === pane }) { tell(LOOM_SPLIT_ASK_PANE, entry.id, fill) }
        needsLayout = true
    }

    public func setSidebarAccessory(pane: LoomSplitPane, trails: Bool, width: CGFloat, collapsedWidth: CGFloat) {
        change(pane) {
            ($0.sizes, $0.is_accessory, $0.trails) = (true, true, trails)
            ($0.min, $0.max, $0.collapsed_width) = (width, width, collapsedWidth)
        }
    }

    public func setWidth(_ width: CGFloat, of pane: LoomSplitPane) { change(pane) { ($0.sizes, $0.min, $0.max) = (true, width, width) } }

    public func setRange(min: CGFloat, max: CGFloat, state: LoomSplitState) {
        tell(LOOM_SPLIT_ASK_RANGE) { ($0.mode, $0.min, $0.max) = (Int64(state.rawValue), min, max) }
    }

    public func needFullsize() { fold(false) }

    func fold(_ folds: Bool) {
        mustMinimisize = folds
        tell(LOOM_SPLIT_ASK_FOLD)
    }

    public func updateSidebarLayout(animated: Bool, _ update: () -> Void) { slide(animated: animated, folds: isFolding, update) }

    private func slide(animated: Bool, folds: Bool, _ update: () -> Void) {
        tell(LOOM_SPLIT_ASK_SLIDE) { ($0.animated, $0.is_on) = (animated, folds) }
        update()
        needsLayout = true
        layoutSubtreeIfNeeded()
        tell(LOOM_SPLIT_ASK_BEGIN_SLIDE)
    }

    public func layout() {
        tell(LOOM_SPLIT_ASK_LAYOUT, insets: true)
        render()
    }

    private func dock(_ pane: LoomSplitPane) {
        let size = (trailingPage ?? view).bounds.size, top = trailingOwner?.splitOwnerNavigationMinY ?? 0
        acts.insert(contentsOf: ask(LOOM_SPLIT_ASK_DOCK) {
            $0.frame = LoomControlRect(x: 0, y: top, width: size.width, height: size.height)
            ($0.insets, $0.is_on) = (LoomSplitInsets(pane.splitPaneInsets), trailingPage == nil)
        }, at: 0)
    }

    private func mount(_ pane: LoomSplitPane, _ frame: CGRect) {
        if !pane.splitPaneIsLoaded { pane.splitPanePrepare(frame: frame) }
        guard !inTrailing(pane) else { return }
        pane.splitPaneView.frame = CGRect(origin: .zero, size: frame.size)
        pane.splitPaneWillAppear(false)
        host.trailingContainer.addSubview(pane.splitPaneView)
        pane.splitPaneDidAppear(false)
        returnFocus(to: pane.splitPaneView)
    }

    private func returnFocus(to paneView: LoomPlatformView) {
        let focus = trailingFocus
        trailingFocus = nil
        guard let window, window.focusTarget == nil || window.focusTarget === window,
              let target = focus?.target(in: window, allowing: { $0.isInside(paneView) }) else { return }
        window.makeFirstResponder(target)
    }

    private func unmount(_ pane: LoomSplitPane, _ act: LoomSplitAct) {
        if act.is_current, let window {
            let focus = LoomFocusReturn(window.focusTarget, host: window.focusedHost)
            trailingFocus = focus.isField(of: host.trailingContainer) ? focus : nil
        }
        if act.leaves { pane.splitPaneWillDisappear(false) }
        pane.splitPaneView.removeFromSuperview()
        if !act.silent { pane.splitPaneDidDisappear(act.animated) }
        if act.empties { host.trailingContainer.removeFromSuperview() }
    }

    private func own(_ owner: LoomSplitTrailingOwner?) {
        guard trailingOwner !== owner else { return }
        _ = trailingOwner?.splitTrailingHost(reservedWidth: nil)
        trailingOwner = owner
    }

    private func raise(_ pane: LoomSplitPane) {
        host.trailingContainer.addSubview(pane.splitPaneView, positioned: .above, relativeTo: nil)
        if let current = docked[plan.current]?.pane { current.splitPaneView.layoutSubtreeIfNeeded() }
    }

    func inHandle(_ point: CGPoint) -> Bool { isHandleActive && handleFrame.contains(point) }

    private func handle(_ name: String, _ arguments: [Value]) {
        switch name {
        case "step": step()
        case "dismiss": docked[plan.current]?.pane.splitPaneDismissOverlay()
        case "grab" where arguments.count == 4, "drag" where arguments.count == 2:
            let allowed = canFold()
            tell(LOOM_SPLIT_ASK_DRAG, insets: columnMinimums != nil) {
                $0.is_on = allowed
                $0.animated = name == "grab"
                if $0.animated { ($0.frame.x, $0.frame.y) = (arguments[2].asFiniteDouble ?? 0, arguments[3].asFiniteDouble ?? 0) }
                ($0.frame.width, $0.frame.height) = (arguments[0].asFiniteDouble ?? 0, arguments[1].asFiniteDouble ?? 0)
            }
        case "release": tell(LOOM_SPLIT_ASK_RELEASE)
        default: break
        }
    }

    public func setTrailing(pane: LoomSplitPane?, width: CGFloat, minimumLeadingWidth: CGFloat, animated: Bool = false, overlayWhenNarrow: Bool = false, replacementIsPop: Bool = false, owner: LoomSplitTrailingOwner? = nil) {
        if pane !== docked[plan.current]?.pane || owner !== trailingOwner { trailingFocus = nil }
        carry()
        let id = pane.map { pane in docked.first { $0.value.pane === pane }?.key ?? names + 1 } ?? 0
        names = Swift.max(names, id)
        docked[id] = pane.map { Docked(pane: $0, owner: owner) }
        tell(LOOM_SPLIT_ASK_REQUEST, id) {
            $0.request = LoomSplitRequest(width: width, content_minimum: minimumLeadingWidth, animated: animated, floats: overlayWhenNarrow, is_pop: replacementIsPop)
            $0.docked = facts
        }
    }

    private var facts: LoomSplitDocked {
        let current = docked[plan.current]?.pane, isDocked = current.map(inTrailing) == true
        return LoomSplitDocked(
            is_covered: trailingOwner?.splitOwnerIsCovered == true && host.trailingContainer.superview != nil, has_current: isDocked,
            sees_current: isDocked && current?.splitPaneView.visibleRect.isEmpty == false)
    }

    public func canShowTrailing(width: CGFloat, minimumLeadingWidth: CGFloat) -> Bool { plan.available - width >= minimumLeadingWidth }

    private func step() {
        let steps = isStepping
        isStepping = true
        if !needsLayout, Host.laysOutAfterFrame { laidOutForFrame = true }
        tell(LOOM_SPLIT_ASK_LOOK)
        isStepping = steps
    }

    func stepAnimations() { tell(LOOM_SPLIT_ASK_STEP) }
}

extension LoomSplit {
    public func setFrameSize(_ newSize: CGSize) {
        view.setFrameSize(CGSize(width: Swift.max(0, newSize.width), height: Swift.max(0, newSize.height)))
    }

    private func slot(_ name: String) -> LoomNativeControl? {
        guard name == "trailing" else { return entries.first { $0.slot == name }?.pane.map { LoomViewSlot($0.splitPaneView) } }
        host.trailingContainer.autoresizingMask = []
        return LoomViewSlot(host.trailingContainer)
    }

    private func inTrailing(_ pane: LoomSplitPane) -> Bool {
        pane.splitPaneIsLoaded && pane.splitPaneView.superview === host.trailingContainer
    }

    private func place(_ paneView: LoomPlatformView, _ rect: CGRect) {
        let current = paneView.frame
        if current.size == rect.size {
            if current.origin != rect.origin {
                paneView.setFrameOrigin(rect.origin)
            }
        } else {
            paneView.frame = rect
        }
    }

    var resizeCursor: LoomSplitCursor {
        let plan = look()
        return plan.cursor_both ? Host.bothCursor : plan.cursor_left ? Host.leftCursor : Host.rightCursor
    }

    final class Host {
        weak var split: LoomSplit?
        let trailingContainer = LoomPlatformView(frame: .zero)
        var explicitRightToLeft: Bool?
        var endResize: (() -> Void)?

        func endHandleLiveResize(windowResizes: Bool) {
            let end = endResize
            endResize = nil
            if !windowResizes { end?() }
        }
    }

    var rightToLeft: Bool { host.explicitRightToLeft ?? LoomPlatformView.interfaceRightToLeft }

    public var userInterfaceLayoutDirection: LayoutDirection {
        get { rightToLeft ? .rightToLeft : .leftToRight }
        set {
            host.explicitRightToLeft = newValue == .rightToLeft
            needsLayout = true
        }
    }

    public var isHidden: Bool {
        get { view.isHidden }
        set { view.isHidden = newValue }
    }

    public func layoutSubtreeIfNeeded() {
        view.layoutSubtreeIfNeeded()
    }

    var window: LoomPlatformWindow? { view.window }

    private func configureHost() {
        view.adoptLayer(true)
        view.backgroundToken = "clear"
        view.showOverflow()
        view.autoresizesSubviews = false
        view.autoresizingMask = [.width, .height]
        view.acceptsFocus = false
        #if LOOM_PORTABLE
        view.nativesFollowPaintOrder = true
        #endif
        host.trailingContainer.adoptLayer(true)
        host.trailingContainer.autoresizingMask = [.minXMargin, .height]
        configurePlatformHost()
    }

    func hoverCursor(at point: CGPoint) -> LoomSplitCursor? {
        inHandle(point) && canFold() ? resizeCursor : nil
    }

    var animationsVisible: Bool {
        guard clockNow == nil else { return true }
        guard let window else { return false }
        return LoomFrameClock.assumeVisible || (Host.isShowing(window) && !window.isMiniaturized && !view.isHiddenOrHasHiddenAncestor && !bounds.isEmpty)
    }
}
