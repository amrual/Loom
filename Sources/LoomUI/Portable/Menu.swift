import CLoomBridge
#if !LOOM_PORTABLE
import class LoomCoreAnimationCA.LoomMenuWindow
#endif
import Foundation
import LoomBridge
import LoomCore
import LoomGeometry
@_exported import struct LoomCore.LoomMenuEntry
@_exported import struct LoomCore.LoomMenuMotion
@_exported import enum LoomCore.LoomMenuNavigation

public enum LoomMenuLayout {
    public static let minWidth: CGFloat = LoomMenuSubtree.minWidth
    public static let clickMaxHeight: CGFloat = LoomMenuSubtree.clickMaxHeight
    public static let hoverMaxHeight: CGFloat = LoomMenuSubtree.hoverMaxHeight

    public static func naturalSize(_ view: any LoomPageView, maxWidth: CGFloat = .infinity) -> CGSize {
        view.updateNow()
        return view.measurePage(in: CGSize(width: maxWidth, height: CGFloat.infinity))
    }

    public static func measure(_ view: any LoomPageView, maxHeight: CGFloat, screenHeight: CGFloat, screenWidth: CGFloat = .infinity, entries: [LoomMenuEntry] = []) -> CGSize {
        let answer = fit(view, in: LoomMenuPlace(), maxHeight: maxHeight, screen: CGSize(width: screenWidth, height: screenHeight), entries: entries)
        return CGSize(width: answer.width, height: answer.height)
    }

    static func fit(_ view: any LoomPageView, in request: LoomMenuPlace, maxHeight: CGFloat, screen: CGSize, overlay: Bool = false, entries: [LoomMenuEntry]) -> LoomMenuPlaced {
        let limits = entries.compactMap { $0.menuHeightLimit.map(Double.init) }
        func place(_ natural: CGSize) -> LoomMenuPlaced {
            var proposal = request
            (proposal.width, proposal.height) = (natural.width, natural.height)
            return loom_menu_place(proposal, minWidth, maxHeight, screen.width, screen.height, overlay, limits, limits.count)
        }
        let free = naturalSize(view)
        var answer = place(free)
        if free.width > answer.width { answer = place(naturalSize(view, maxWidth: answer.width)) }
        if let scrolls = view.runtime.value(of: "scrolls"), scrolls.isTruthy != answer.scrolls {
            view.runtime.set("scrolls", .bool(answer.scrolls))
        }
        view.frame = CGRect(x: 0, y: 0, width: answer.width, height: answer.height)
        view.updateNow()
        return answer
    }
}

public final class LoomMenuPresenter {
    public enum AppearMode {
        case click, hover
        public var maxHeight: CGFloat { self == .click ? LoomMenuLayout.clickMaxHeight : LoomMenuLayout.hoverMaxHeight }
    }

    public struct Style {
        public var backdrop: LoomMenuPanel.Backdrop
        public var dark, rim, consumeOutsideClick, keyboardSubmenus: Bool
        public var fill: LoomColor, cornerRadius: CGFloat
        public init(backdrop: LoomMenuPanel.Backdrop, dark: Bool, fill: LoomColor, cornerRadius: CGFloat = LoomMenuPanel.cornerRadius, rim: Bool = true, consumeOutsideClick: Bool = false, keyboardSubmenus: Bool = false) {
            (self.backdrop, self.dark, self.fill, self.cornerRadius) = (backdrop, dark, fill, cornerRadius)
            (self.rim, self.consumeOutsideClick, self.keyboardSubmenus) = (rim, consumeOutsideClick, keyboardSubmenus)
        }
    }

    public final class Level {
        var entries: [LoomMenuEntry]
        let window: LoomMenuWindow, surface: LoomMenuSurface
        public let content: any LoomPageView
        var parentRow: Int?, source: AnyObject?
        var clickReceipt: Value?
        var location: (() -> CGRect?)?
        var lit: () -> LoomMenuStep? = { nil }
        var selected: Int? { lit().flatMap { $0.selected < 0 ? nil : $0.selected } }
        var hovered: Int? { lit().flatMap { $0.hovered < 0 ? nil : $0.hovered } }

        init(entries: [LoomMenuEntry], window: LoomMenuWindow, surface: LoomMenuSurface, content: any LoomPageView, parentRow: Int?) {
            (self.entries, self.window, self.surface, self.content, self.parentRow) = (entries, window, surface, content, parentRow)
        }

        var frame: CGRect {
            get { window.convertToScreen(surface.frame) }
            set { surface.frame = window.convertFromScreen(newValue) }
        }

        func contains(_ screenPoint: CGPoint) -> Bool { surface.contains(screenPoint) }
        func target(_ row: Int, holding receipt: Value? = nil) -> (rect: CGRect, receipt: Value)? {
            if receipt != .bool(true), let page = content.presentedPage, (try? page.scope(presented: true)) == nil { content.updateNow() }
            return try? content.popoverTarget("menu.\(row)", holding: receipt)
        }
    }

    public struct TopPanel {
        public let view: LoomHost
        public var size: CGSize, extra: CGFloat
        public var alignsToOuterFrame = false
        public var appear: ((CGPoint) -> Void)?, shown: ((CGFloat) -> Void)?

        public init(view: LoomHost, size: CGSize? = nil, extra: CGFloat = 0, appear: ((CGPoint) -> Void)? = nil, shown: ((CGFloat) -> Void)? = nil) {
            (self.view, self.size, self.extra, self.appear, self.shown) = (view, size ?? view.frame.size, extra, appear, shown)
        }
    }

    public static let topPanelOverlap = LoomMenuPlacement.topPanelOverlap, topPanelDrop = LoomMenuPlacement.topPanelDrop

    public private(set) var style: Style
    public let appearMode: AppearMode
    public var name: String?, maxHeight: CGFloat
    public var betterInside = false, bottomAnchor = false, staysAtTrigger = false
    public var anchorRect: CGRect?
    public var blocksParentInput = false, usesWindowKeyboardRouting = false
    public var onPick: (([Int]) -> Void)?
    public var onHover: (([Int], LoomMenuEntry) -> Void)?
    public var onClose: (() -> Void)?, onShow: (() -> Void)?
    public var onLevel: ((any LoomPageView, AnyObject?) -> Void)?, onLoadMore: ((AnyObject?) -> Void)?
    public var onEvent: ((String, [Value]) -> Bool)?
    public var shouldPick: (([Int], LoomMenuEntry) -> Bool)?
    public var rootSource: AnyObject?, firstRow: Int?
    public var announceAccessibility: ((any LoomPageView) -> Void)?
    public weak var morphOwner: LoomHost?
    public var topPanel: TopPanel?
    public var topPanelWindow: LoomMenuWindow? { topPanelShown ? host : nil }
    public weak var sidePanelWindow: LoomHostWindow?

    private let entries: [LoomMenuEntry]
    private let makeContent: (Value) -> any LoomPageView
    public private(set) var levels: [Level] = []
    private var mountingLevels = 0
    private var host: LoomMenuWindow?
    private var topPanelShown = false
    private weak var parentWindow: LoomHostWindow?
    private weak var parentView: LoomHost?
    private var monitor: LoomEventMonitor?, openingPress: LoomOpeningPress?
    private var interacted = false, trigger = (at: CGPoint.zero, time: 0.0)
    private var stack: LoomBridgeObject?, identities: [Value: UInt64] = [.null: 0]
    private var entriesRevision: UInt64 = 0, wakeTimer: Timer?
    public private(set) var isClosed = false
    public private(set) var pickedRow: (entry: LoomMenuEntry, content: any LoomPageView, rect: CGRect)?

    private static var presenters: [() -> LoomMenuPresenter?] = []
    private static var shown: [LoomMenuPresenter] { presenters.compactMap { $0() } }

    public init(entries: [LoomMenuEntry], style: Style, appearMode: AppearMode = .click, maxHeight: CGFloat? = nil, makeContent: @escaping (Value) -> any LoomPageView) {
        (self.entries, self.style) = (LoomMenuEntry.purify(entries), style)
        (self.appearMode, self.maxHeight, self.makeContent) = (appearMode, maxHeight ?? appearMode.maxHeight, makeContent)
    }

    deinit { teardown() }

    static func click(in runtime: LoomRustSession, id: String, at point: CGPoint, perform: () -> Bool) -> Bool {
        guard id.hasPrefix("menu."), let level = shown.last(where: { $0.active != nil })?.levels.first(where: { $0.content.runtime === runtime }) else { return perform() }
        if let page = level.content.presentedPage, (try? page.scope(presented: true)) == nil { level.content.updateNow() }
        guard let hit = level.content.pressedInstance(at: point, id: id) else { return false }
        let previous = level.clickReceipt
        defer { level.clickReceipt = previous }
        level.clickReceipt = hit
        return perform()
    }

    public static var isShown: Bool { isShown(excluding: []) }

    package static var front: AnyObject? { shown.last { $0.active != nil }?.active }

    public static func isShown(excluding names: [String]) -> Bool {
        LoomMenuVisibilityPolicy.isShown(shown, excluding: names) { ($0.isClosed, $0.name) }
    }

    public static func closeAll() { for presenter in shown { presenter.close() } }

    public static func consumeOutsidePress(_ event: LoomInputEvent) {
        LoomMenuMonitor.followPress(event) { same, drag, up in
            var asked = LoomMenuEvent()
            asked.kind = LoomMenuEventOutside
            asked.outside = LoomMenuOutside(sameButton: same, drag: drag, up: up)
            let step = loom_menu_stack(0, asked, nil, 0, nil, 0, nil, 0, nil, 0)
            return (step.swallow, step.cleared)
        }
    }

    #if DEBUG
    public var liveDocument: AnyObject?

    public func reloadDocument(_ document: Document, context: LoomUIContext) {
        for (index, level) in levels.enumerated() {
            level.content.reload(context: context, document: document)
            resize(level, at: index)
            level.content.postLayoutChange()
        }
    }
    #endif

    public var menuFrame: CGRect? { levels.first?.frame }

    public var windows: [LoomMenuWindow] { host.map { [$0] } ?? [] }

    private static var keepOpen = LoomMenuKeepOpenToken<LoomMenuPresenter>()

    public static func keepOpenOnNextMouseUp(for view: LoomHost? = nil) {
        keepOpen.arm(from: shown) { presenter in
            guard let view else { return true }
            return presenter.topPanel.map { view.isInside($0.view) } ?? false
        }
    }

    private var hasSourceWindow: Bool { parentWindow != nil && parentView?.owningWindow === parentWindow }
    public static func topPanelFrame(menu rect: CGRect, size: CGSize, extra: CGFloat, alignsToOuterFrame: Bool = false) -> CGRect {
        var place = LoomMenuPlace(CGSize(width: rect.width - 2 * LoomMenuPlacement.inset, height: rect.height - 2 * LoomMenuPlacement.inset), shown: rect)
        (place.panelWidth, place.panelHeight, place.extra, place.outer) = (size.width, size.height, extra, alignsToOuterFrame)
        return place.placed.panel.tokenRect
    }

    public func show(event: LoomInputEvent, from view: LoomHost) {
        LoomPlatformView.releaseActivePointerLock()
        guard !entries.isEmpty, let window = event.eventWindow ?? view.owningWindow, let screen = window.menuScreen ?? .main else { return }
        LoomMenuWindow.finishDismissals(over: window)
        if appearMode == .click, let press = LoomOpeningPress.current(in: window, event: event) {
            openingPress = press
            let inMenu = { [weak window] (point: CGPoint) in window.map { $0.menuPoint($0.convertPoint(fromScreen: point)) } ?? point }
            var start: CGPoint? = inMenu(press.start)
            let track = { [weak self] (point: CGPoint) -> (Int, Int)? in
                guard let self else { return nil }
                if let origin = start {
                    start = nil
                    _ = self.openingRow(at: origin, event: LoomMenuEventPress)
                }
                return self.openingRow(at: inMenu(point), event: LoomMenuEventDrag)
            }
            press.onDrag = { _ = track($0) }
            press.onRelease = { [weak self] point, dragged in self?.releaseOpeningPress(dragged ? track(point) : nil) }
            press.protect()
        }
        LoomMenuPresenter.presenters.removeAll { $0() == nil }
        LoomMenuPresenter.presenters.append { [weak self] in self }
        parentWindow = window
        parentView = view
        if let morphOwner { LoomModalMorphContext.registerOwner(morphOwner) }
        trigger = (window.menuPoint(event.locationInWindow), event.timestamp)
        let request = place(button: appearMode == .hover ? view.screenFrame : nil) {
            let pointer = LoomMenuScreen.pointer
            ($0.x, $0.y, $0.pointerX, $0.pointerY) = (trigger.at.x, trigger.at.y, pointer.x, pointer.y)
            ($0.event, $0.numbered, $0.bottom) = (event.eventKind.rawValue, event.eventKind.rawValue <= LoomEventKind.otherUp.rawValue && event.eventNumber != 0, bottomAnchor)
        }
        let (level, opened, placed) = makeLevel(entries, screen: screen, request: request, parentRow: nil, source: rootSource)
        levels.append(level); apply(opened, to: level); level.frame = placed.frame.tokenRect; host?.fit()
        level.window.show(asMain: level.surface.panel.backdrop == .glass)
        if appearMode == .click || LoomMenuPanel.motion?.show != nil { level.surface.panel.animateShow(anchor: CGPoint(x: placed.x, y: placed.y)) }
        else { level.surface.fadeIn() }
        if let announceAccessibility { announceAccessibility(level.content) }
        else { level.content.postLayoutChange() }
        if let topPanel { presentTopPanel(topPanel, at: placed, over: level) }
        if let firstRow { select(level, firstRow, animated: false) }
        guard hasSourceWindow else { close(); return }
        install()
        onShow?()
    }

    private func presentTopPanel(_ panel: TopPanel, at placed: LoomMenuPlaced, over level: Level) {
        level.window.addTopPanel(panel.view, frame: placed.panel.tokenRect, content: placed.strip.tokenRect, below: level.surface); topPanelShown = true; host?.fit()
        panel.shown?(level.surface.panel.bounds.height)
        if let appear = panel.appear { appear(panel.view.point(fromScreen: CGPoint(x: placed.cursorX, y: placed.cursorY))) }
        else { level.window.showTopPanel(from: CGPoint(x: placed.panelX, y: placed.panelY)) }
    }

    private func makeHost() -> LoomMenuWindow { let w = LoomMenuWindow(over: parentWindow, dark: style.dark); host = w; return w }

    private func makeLevel(_ entries: [LoomMenuEntry], screen: LoomMenuScreen, request: LoomMenuPlace, parentRow: Int?, source: AnyObject?, from mouse: CGPoint? = nil, keyboard: Bool = false) -> (Level, LoomMenuStep, LoomMenuPlaced) {
        let content = makeContent(.list(entries.map { $0.data }))
        content.backgroundToken = "clear"
        content.preservesPointerFocus = { _ in true }
        let placed = LoomMenuLayout.fit(content, in: request, maxHeight: maxHeight, screen: screen.visibleFrame.size, overlay: LoomMenuScreen.overlay, entries: entries)
        let surface = LoomMenuSurface(content: content, style: (style.backdrop, style.dark, style.fill, style.cornerRadius, style.rim), size: CGSize(width: placed.width, height: placed.height), scale: screen.scale)
        let panel = surface.panel
        let window = host ?? makeHost()
        window.add(surface)
        let level = Level(entries: entries, window: window, surface: surface, content: content, parentRow: parentRow)
        level.source = source
        level.lit = { [weak self, weak level] in
            guard let self, let index = self.levels.firstIndex(where: { $0 === level }) else { return nil }
            return self.send(LoomMenuEventState, index).step
        }
        panel.moved = { [weak self, weak level] event in
            guard let self, let level, self.levels.last(where: { $0.contains(LoomMenuScreen.pointer) }) === level else { return }
            level.content.mouseMoved(with: event)
            self.pointerMoved(in: level)
        }
        panel.exited = { [weak self, weak level] event in
            guard let self, let level else { return }
            level.content.mouseExited(with: event)
            self.pointerExited(level)
        }
        content.onEmit = { [weak self, weak level] name, args in
            guard let self, let level else { return }
            if name == "menuLoadMore" { self.onLoadMore?(level.source); return }
            if name != "menuPick", name != "menuOpen" { if self.onEvent?(name, args) == true { self.closeAll() }; return }
            if let index = args.first?.asInt { self.activate(level, row: index, byMouse: name == "menuPick") }
        }
        mountingLevels += 1
        defer { mountingLevels -= 1 }
        let step = hand(entries, at: levels.count, parentRow: parentRow, from: mouse, keyboard: keyboard)
        onLevel?(content, source)
        return (level, step, placed)
    }

    #if LOOM_PORTABLE
    public func wear(_ style: Style) {
        self.style = style
        for level in levels { level.surface.panel.wear(dark: style.dark, fill: style.fill) }
    }
    #endif

    @discardableResult
    public func update(source: AnyObject? = nil, entries: [LoomMenuEntry], replaceSubmenu: Bool = false) -> Bool {
        guard !isClosed else { return false }
        var entries = LoomMenuEntry.purify(entries)
        for (index, level) in levels.enumerated() where source == nil || level.source === source {
            guard index < levels.count, levels[index] === level else { continue }
            let step = hand(entries, at: index, parentRow: level.parentRow)
            apply(step)
            if step.dismiss == index { return false }
            level.entries = entries
            if index + 1 < levels.count { levels[index + 1].parentRow = row(step.childParent) }
            display(step, on: level)
            level.content.runtime.set("items", .list(entries.map { $0.data }))
            resize(level, at: index)
            if let row = row(step.present) { presentSubmenu(from: level, row: row) }
            if source == nil, entries.indices.contains(step.childParent) {
                entries = entries[step.childParent].submenu
            }
        }
        guard replaceSubmenu, let source, !entries.isEmpty else { return !replaceSubmenu }
        var found = false
        for (index, level) in levels.enumerated() where LoomMenuSubtree.replaceSubmenu(&level.entries, source: source, with: entries) {
            found = true
            for (row, entry) in level.entries.enumerated() where entry.source === source {
                apply(send(LoomMenuEventLoaded, index, row).step)
            }
        }
        return found
    }

    private func resize(_ level: Level, at index: Int) {
        guard let screen = level.window.menuScreen ?? parentWindow?.menuScreen else { return }
        let old = level.frame
        let request = place(shown: old, parent: index == 0 ? nil : levels[index - 1])
        let placed = LoomMenuLayout.fit(level.content, in: request, maxHeight: maxHeight, screen: screen.visibleFrame.size, overlay: LoomMenuScreen.overlay, entries: level.entries)
        let frame = placed.frame.tokenRect
        guard frame != old else { return }
        level.frame = frame
        if index == 0, topPanel != nil, topPanelShown { host?.moveTopPanel(to: placed.panel.tokenRect) }
        host?.fit()
        if index == 0 { topPanel?.shown?(level.surface.panel.bounds.height) }
    }

    private func place(shown: CGRect? = nil, row: CGRect? = nil, button: CGRect? = nil, parent: Level? = nil,
                       opening: (inout LoomMenuPlace) -> Void = { _ in }) -> LoomMenuPlace {
        let owner = parentWindow, screen = owner?.menuScreen
        var place = LoomMenuPlace(shown: shown, row: row, button: button, source: anchorRect, parent: parent?.frame,
                                  owner: screen == nil ? nil : owner?.menuFrame, screen: screen?.visibleFrame)
        (place.stays, place.inside, place.full, place.rtl) = (staysAtTrigger, betterInside, owner?.fillsScreen == true, LoomPlatformView.interfaceRightToLeft)
        if let panel = topPanel {
            (place.panelWidth, place.panelHeight, place.extra, place.outer) = (panel.size.width, panel.size.height, panel.extra, panel.alignsToOuterFrame)
            (place.stripWidth, place.stripHeight) = (panel.view.frame.width, panel.view.frame.height)
        }
        opening(&place)
        return place
    }

    private func install() {
        guard monitor == nil else { return }
        monitor = LoomMenuMonitor(over: parentWindow, source: parentView, crossings: blocksParentInput, owns: { [weak self] window in
            self?.windows.contains { $0 === window } == true
        }, handle: { [weak self] event in self?.isClosed == false ? self?.handle(event) : event },
        sourceMoved: { [weak self] in if self?.hasSourceWindow == false { self?.close() } },
        closeAll: { [weak self] in self?.closeAll() }, close: { [weak self] in self?.close() })
    }

    func handle(_ event: LoomInputEvent) -> LoomInputEvent? {
        if openingPress?.consume(event) == true { return nil }
        let routedEvent = host.map { $0.route(event) } ?? event
        let eventWindow = routedEvent?.eventWindow
        let inMenu = routedEvent.map { host?.takes($0) == true } == true
        let isSidePanel = sidePanelWindow != nil && eventWindow === sidePanelWindow
        let isParentEvent = !inMenu && parentWindow != nil && eventWindow === parentWindow
        let expandedWindow = topPanelWindow != nil ? topPanel?.view.owningWindow : nil
        let hasExpandedTopPanel = expandedWindow != nil && expandedWindow !== topPanelWindow
        let kind = LoomMenuEventPolicy.EventKind(routedEvent ?? event), pointer = LoomMenuScreen.pointer
        let frame = appearMode == .hover ? parentView?.screenFrame : nil
        let context = LoomMenuContext(hover: appearMode == .hover, consumeOutside: style.consumeOutsideClick,
            blocksParent: blocksParentInput, windowKeyboard: usesWindowKeyboardRouting, inMenu: inMenu,
            sidePanel: isSidePanel, parentEvent: isParentEvent, routed: routedEvent != nil,
            expanded: hasExpandedTopPanel, inExpanded: hasExpandedTopPanel && eventWindow === expandedWindow,
            top: kind == .leftMouseUp && routedEvent.map { host?.isTopPanel($0, view: topPanel?.view) == true } == true,
            moved: hypot(pointer.x - trigger.at.x, pointer.y - trigger.at.y), held: event.timestamp - trigger.time,
            hoverKnown: frame != nil, hoverInside: frame.map { holds(pointer, button: $0) } ?? false)
        if (routedEvent ?? event).eventKind == .keyDown {
            let (taken, step) = keyDown(event, seen: LoomMenuSeen(code: kind.code, context: context, interacted: interacted))
            return !step.routed ? routedEvent : taken || step.swallow ? nil : event
        }
        let route = LoomMenuEventPolicy.route(kind, stack: stack?.id ?? 0, context: context, interacted: &interacted, wake: wake, consumeKeepOpen: { Self.keepOpen.consume(for: self) })
        switch route.action {
        case LoomMenuRoutePick:
            releaseOpeningPress(openingRow(at: pointer, event: LoomMenuEventHit))
        case LoomMenuRouteClose, LoomMenuRouteOutsideDrag:
            if route.action == LoomMenuRouteOutsideDrag { Self.consumeOutsidePress(event) }
            closeAll()
        case LoomMenuRouteCloseAsync:
            DispatchQueue.main.async { [weak self] in self?.closeAll() }
        case LoomMenuRouteCloseUnanimated:
            close(animated: false)
        default: break
        }
        return route.swallow ? nil : routedEvent
    }

    private var active: Level? { levels.last }

    private func openingRow(at point: CGPoint, event: Int) -> (Int, Int)? {
        let covered = event == LoomMenuEventPress && levels.first?.contains(point) == true
        var inside = false
        let hit = LoomMenuPointer.openingPressTarget(dragged: !isClosed, levels: levels.indices, contains: {
            let content = levels[$0].content
            return content.bounds.contains(content.point(fromScreen: point))
        }, row: { index in
            inside = true
            let content = levels[index].content
            return pointerRows(in: content, level: index, at: content.point(fromScreen: point), event: event, covered: covered).hovered
        })
        if !inside, event != LoomMenuEventHit { _ = send(event) { $0.covered = covered } }
        return hit
    }

    private func releaseOpeningPress(_ target: (Int, Int)?) {
        (openingPress, interacted) = (nil, true)
        if let (level, row) = target { activate(levels[level], row: row, byMouse: true) }
    }

    @discardableResult
    public func handleKeyDown(_ event: LoomInputEvent, priority: Bool = false) -> Bool { keyDown(event, priority: priority).taken }

    private func keyDown(_ event: LoomInputEvent, seen: LoomMenuSeen? = nil, priority: Bool = false) -> (taken: Bool, step: LoomMenuStep) {
        guard let level = active else { return (false, LoomMenuStep()) }
        let step = send(LoomMenuEventKey, text: Array((event.characters ?? "").utf8)) {
            $0.stroke = LoomMenuStroke(event, priority: priority)
            $0.seen = seen ?? LoomMenuSeen()
        }.step
        if priority && !step.routed { return (false, step) }
        apply(step)
        let immediate = step.action == LoomMenuAnswerSelected && step.reveals && mountingLevels == 0
            && level.entries.indices.contains(step.selected) && level.entries[step.selected].hasSubmenu
        if immediate, let id = level.content.firstScrollIdentity {
            _ = level.content.runtime.request([.string("scrollFlight"), .int(Int(truncatingIfNeeded: id)), .bool(false)], observing: true)
        }
        if let active { display(step, on: active, animated: !immediate) }
        return (perform(step, on: level) || priority, step)
    }

    public func invokeKeyEquivalent(_ key: String) {
        guard let level = active else { return }
        let step = send(LoomMenuEventShortcut, levels.count - 1, text: Array(key.utf8)).step
        apply(step, to: level)
    }

    func select(_ level: Level, _ row: Int?, reveals: Bool = true, animated: Bool = true) {
        guard let index = levels.firstIndex(where: { $0 === level }) else { return }
        let step = send(LoomMenuEventSelect, index, row ?? -1) { $0.reveals = reveals }.step
        apply(step, to: level, animated: animated)
    }

    private func send(_ kind: Int, _ level: Int = 0, _ row: Int = -1, rows: [LoomMenuRowText] = [], spots: [LoomMenuPointerSpot] = [], text: [UInt8] = [],
                      room: Int = 0, _ set: (inout LoomMenuEvent) -> Void = { _ in }) -> (step: LoomMenuStep, path: [Int]) {
        var event = LoomMenuEvent()
        var path = [Int](repeating: 0, count: room)
        event.kind = kind
        event.level = level
        event.row = row
        set(&event)
        let step = loom_menu_stack(stack?.id ?? 0, event, rows, rows.count, spots, spots.count, text, text.count, &path, path.count)
        return (step, path)
    }

    private func row(_ value: Int) -> Int? { value < 0 ? nil : value }

    func hand(_ entries: [LoomMenuEntry], at level: Int, parentRow: Int?, from mouse: CGPoint? = nil, keyboard: Bool = false) -> LoomMenuStep {
        var text: [UInt8] = []
        func add(_ s: String) -> UInt32 { text.append(contentsOf: s.utf8); return UInt32(clamping: s.utf8.count) }
        let rows = entries.map { entry in
            let id = identities[entry.id] ?? UInt64(identities.count)
            identities[entry.id] = id
            return LoomMenuRowText(id: id, source: entry.source.map { UInt64(UInt(bitPattern: ObjectIdentifier($0))) } ?? 0,
                                   title: add(entry.title), equivalent: add(entry.key), flags: entry.menuFlags)
        }
        let step = send(LoomMenuEventRows, level, rows: rows, text: text) {
            $0.opening = LoomMenuOpening(parent: parentRow ?? -1, submenus: style.keyboardSubmenus, from: mouse != nil,
                                         x: Double(mouse?.x ?? 0), y: Double(mouse?.y ?? 0), keyboard: keyboard)
        }.step
        if stack == nil { stack = try? LoomBridgeObject(step.stack) }
        return step
    }

    private func apply(_ step: LoomMenuStep, to level: Level? = nil, animated: Bool = true) {
        if stack != nil { entriesRevision = step.revision }
        wake(after: step.wake)
        if let from = row(step.dismiss), from < levels.count { dismiss(from: from, clearing: step.cleared) }
        if let level { display(step, on: level, animated: animated) }
    }

    private func display(_ step: LoomMenuStep, on level: Level, animated: Bool = true) {
        if step.hovers {
            level.content.runtime.set("hovered", .int(step.hovered))
        }
        if step.selects {
            level.content.runtime.set("selected", .int(step.selected))
            if step.reveals, let row = row(step.selected) { level.content.reveal(id: "menu.\(row)", animated: animated, flash: false) }
            speak()
        }
        if step.action == LoomMenuAnswerEquivalent, step.opens {
            level.location = level.content.popoverLocation("menu.\(step.row)")
        }
    }

    private func speak() {
        #if LOOM_PORTABLE
        for level in levels { if let view = level.content as? LoomView { view.surface.speak(level !== active ? nil : level.selected.flatMap { view.element(id: "menu.\($0)") }) } }
        #endif
    }

    func activate(_ level: Level, row: Int, byMouse: Bool, shortcut: Bool = false) {
        guard !isClosed, level.entries.indices.contains(row) else { return }
        guard let index = levels.firstIndex(where: { $0 === level }), hasSourceWindow else { close(); return }
        let (step, path) = send(LoomMenuEventActivate, index, row, room: index + 1) { $0.mouse = byMouse }
        let action = step.action
        if action == 2 || action == 3 { presentSubmenu(from: level, row: row, keyboard: action == 3) }
        guard action == 1 else { return }
        let entry = level.entries[row], revision = entriesRevision
        if let shouldPick, !shouldPick(path, entry) { return }
        guard !isClosed, revision == entriesRevision else { return }
        let rect = level.target(row, holding: byMouse && level.content.runtime.isHandlingDirectInput ? level.clickReceipt ?? .bool(true) : nil)?.rect
        guard shortcut || rect != nil else { close(); return }
        wakeTimer?.invalidate(); wakeTimer = nil
        if let rect, let image = LoomModalMorph.controlImage(level.content, rect: rect) {
            LoomModalMorphContext.register(image: image, screenRect: level.content.windowScreenRect(rect))
        }
        pickedRow = (entry, level.content, rect ?? .null)
        onPick?(path)
        pickedRow = nil; closeAll()
    }

    private func wake(after seconds: Double) {
        guard seconds != -2 else { return }
        wakeTimer?.invalidate()
        wakeTimer = seconds < 0 || isClosed ? nil : Timer(timeInterval: seconds, repeats: false) { [weak self] _ in self?.wakeUp() }
        if let wakeTimer { RunLoop.main.add(wakeTimer, forMode: .common) }
    }

    func wakeUp() {
        let mouse = LoomMenuScreen.pointer
        let spots = levels.map { level in
            let shown = level.content.presentedPage
            let point = shown == nil ? .zero : level.content.point(fromScreen: mouse)
            return LoomMenuPointerSpot(page: shown?.id ?? 0, x: point.x, y: point.y, inside: level.contains(mouse))
        }
        let (step, path) = send(LoomMenuEventDue, spots: spots, room: levels.count)
        let found = levels.indices.contains(step.level) ? levels[step.level] : nil
        apply(step)
        perform(step, on: found, path: path)
    }

    @discardableResult
    private func perform(_ step: LoomMenuStep, on level: Level?, path: [Int] = []) -> Bool {
        switch (Int(step.action), isClosed ? nil : level) {
        case (LoomMenuAnswerPass, _): return false
        case (LoomMenuAnswerClose, _): closeAll()
        case (LoomMenuAnswerOpen, let level?): presentSubmenu(from: level, row: step.row)
        case (LoomMenuAnswerRest, let level?): pointerMoved(in: level, rested: true)
        case (LoomMenuAnswerHover, let level?) where level.entries.indices.contains(step.row):
            if hasSourceWindow {
                onHover?(Array(path.prefix(step.level + 1)), level.entries[step.row])
            } else {
                close()
            }
        case (LoomMenuAnswerShortcut, let level?):
            if let location = level.location, location() == nil {
                close()
            } else {
                activate(level, row: step.row, byMouse: false, shortcut: true)
            }
        case (LoomMenuAnswerPick, let level?): activate(level, row: step.row, byMouse: false)
        default: break
        }
        return true
    }

    public static func growth(from button: CGRect, to size: CGSize, radius: CGFloat, still: Bool, closingAfter seconds: Double? = nil, asking view: any LoomPageView) -> (button: LoomKeyframes, panel: LoomKeyframes, content: LoomKeyframes, start: Double, blur: Double)? {
        let numbers = [button.minX, button.minY, button.width, button.height, size.width, size.height, radius].map { Value.double(Double($0)) }
        guard var reader = view.presentedPage?.observe([.string("menuGrowth")] + numbers + [.bool(still), seconds.map(Value.double) ?? .null]),
              let start = reader.double(), let duration = reader.double(), let blur = reader.double() else { return nil }
        let parts = (0 ..< 3).compactMap { _ in
            reader.items { part in part.text().flatMap { name in part.items(minimum: 8) { $0.double() }.map { (name, $0) } } }
                .map { LoomKeyframes(values: Dictionary($0) { first, _ in first }, duration: duration) }
        }
        return parts.count == 3 ? (parts[0], parts[1], parts[2], start, blur) : nil
    }

    func pointerRows(in content: any LoomPageView, level: Int, at point: CGPoint, includingHighlight: Bool = false, event: Int = LoomMenuEventHit, covered: Bool = false) -> (hovered: Int?, highlighted: Int?) {
        let step = send(event, level) {
            $0.covered = covered
            $0.pointer.page = content.presentedPage?.id ?? 0
            ($0.pointer.x, $0.pointer.y) = (point.x, point.y)
            $0.pointer.handles = includingHighlight
        }.step
        return (row(step.hovered), row(step.selected))
    }

    func pointerMoved(in level: Level, at mouse: CGPoint = LoomMenuScreen.pointer, rested: Bool = false) {
        guard let index = levels.firstIndex(where: { $0 === level }) else { return }
        let child = levels.dropFirst(index + 1).first
        var page: UInt64 = 0, point = CGPoint.zero
        if let shown = level.content.presentedPage {
            (page, point) = (shown.id, level.content.point(fromScreen: mouse))
        }
        let submenu = child?.frame.insetBy(dx: LoomMenuPlacement.inset, dy: LoomMenuPlacement.inset) ?? .zero
        let step = send(LoomMenuEventPointer, index) {
            $0.pointer = LoomMenuPointerEvent(page: page, x: point.x, y: point.y, screenX: mouse.x, screenY: mouse.y,
                                              submenu: .init(submenu), handles: onHover != nil, rested: rested)
        }.step
        apply(step, to: level)
    }

    private func pointerExited(_ level: Level) {
        let frame = appearMode == .hover ? parentView?.screenFrame : nil
        let inside = frame.map { holds(LoomMenuScreen.pointer, button: $0) } ?? false
        let step = send(LoomMenuEventExited, levels.firstIndex { $0 === level } ?? levels.count) {
            $0.exit = LoomMenuExit(handles: onHover != nil, leaves: frame != nil, inside: inside)
        }.step
        apply(step, to: level)
    }

    private func holds(_ point: CGPoint, button: CGRect) -> Bool { button.contains(point) || levels.contains { $0.contains(point) } }

    private func dismiss(from index: Int, clearing: Bool) {
        let removed = levels[index...]
        levels.removeSubrange(index...)
        if clearing, let parent = levels.last {
            parent.content.runtime.set("selected", .int(-1))
            speak()
        }
        speak()
        for level in removed {
            level.content.onEmit = nil
            level.surface.dismiss { [weak self] in self?.host?.fit() }
        }
    }

    func presentSubmenu(from level: Level, row: Int, keyboard: Bool = false) {
        guard let index = levels.firstIndex(where: { $0 === level }), !isClosed, row >= 0, row < level.entries.count else { return }
        let entry = level.entries[row]
        let step = send(LoomMenuEventChild, index, row) {
            $0.child = LoomMenuChild(empty: entry.submenu.isEmpty, canLoad: entry.loadSubmenu != nil, keyboard: keyboard)
        }.step
        apply(step, to: step.selects && levels.indices.contains(index + 1) ? levels[index + 1] : nil)
        guard step.action != 0 else { return }
        guard hasSourceWindow, let screen = level.window.menuScreen ?? parentWindow?.menuScreen ?? .main, let target = level.target(row) else { close(); return }
        if !step.opens {
            guard step.load != 0, let load = entry.loadSubmenu else { return }
            let request = step.load
            load { [weak self, weak level, weak source = entry.source] entries in
                let entries = LoomMenuEntry.purify(entries)
                guard let self, let level, !self.isClosed, let at = self.levels.firstIndex(where: { $0 === level }) else { return }
                let current = level.entries.indices.contains(row) ? level.entries[row] : nil
                let under = self.pointerRows(in: level.content, level: at, at: level.content.point(fromScreen: LoomMenuScreen.pointer)).hovered ?? -1
                let answer = self.send(LoomMenuEventLoaded, at, row) {
                    $0.arrival = LoomMenuArrival(request: request, under: under, nonempty: !entries.isEmpty,
                                                 sameSource: current?.source === source, hasSource: source != nil)
                }.step
                guard answer.opens else { return }
                guard self.hasSourceWindow, level.target(row, holding: target.receipt) != nil else { self.close(); return }
                level.entries[row].submenu = entries; level.entries[row].loadSubmenu = nil
                guard answer.action != 0 else { return }
                self.presentSubmenu(from: level, row: row, keyboard: answer.action == 2)
            }
            return
        }
        let anchor = level.content.screenRect(target.rect)
        var request = place(row: anchor, parent: level)
        (request.rowWidth, request.rowHeight) = (target.rect.width, target.rect.height)
        var (child, opened, placed) = makeLevel(entry.submenu, screen: screen, request: request, parentRow: row, source: entry.source, from: LoomMenuScreen.pointer, keyboard: keyboard)
        select(level, row)
        guard let itemRect = level.target(row, holding: target.receipt)?.rect else { close(); return }
        let current = level.content.screenRect(itemRect)
        if current != anchor || itemRect.size != target.rect.size {
            request = place(row: current, parent: level)
            (request.rowWidth, request.rowHeight) = (itemRect.width, itemRect.height)
            (request.width, request.height) = (placed.width, placed.height)
            placed = request.placed
        }
        levels.append(child); apply(opened, to: child); speak(); child.frame = placed.frame.tokenRect; host?.fit()
        child.surface.panel.animateShow(anchor: CGPoint(x: placed.x, y: placed.y), fromScale: LoomMenuPanel.submenuAppearScale)
        child.content.postLayoutChange()
    }

    public func closeAll() { LoomMenuPresenter.closeAll(); close() }
    public func close() { close(animated: true) }
    private func close(animated: Bool) {
        guard !isClosed else { return }
        isClosed = true
        LoomMenuPresenter.presenters.removeAll { $0() == nil || $0() === self }
        let closing = levels
        levels.removeAll()
        teardown()
        for level in closing { level.content.onEmit = nil }
        host?.dismiss(over: parentWindow, animated: animated)
        (host, stack) = (nil, nil); topPanelShown = false; onClose?()
        if let owner = morphOwner { DispatchQueue.main.async { [weak owner] in if let owner { LoomModalMorphContext.clearOwner(owner) } } }
    }

    private func teardown() {
        openingPress = nil; monitor?.cancel(); monitor = nil
        wakeTimer?.invalidate(); wakeTimer = nil
    }
}
