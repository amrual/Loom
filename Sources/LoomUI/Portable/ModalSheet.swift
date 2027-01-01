import Foundation
import LoomApp; import LoomCore
import LoomNavigation

final class ModalSheet {
    private typealias Keys = LoomDocumentModal.Bindings
    private typealias Hooks = LoomDocumentModal
    private typealias Shape = (rect: CGRect, radius: CGFloat, corners: LoomPlatformCorners)
    private typealias Origin = (view: LoomPlatformView, shape: Shape, region: LoomDocumentModal.Region?)

    static var sheets: [Int: () -> ModalSheet?] = [:]
    static var live: [ModalSheet] { sheets.values.compactMap { $0() } }
    private static var count = 0

    private(set) weak var page: Page?
    let identity: Value, window: LoomPlatformWindow, parentView: LoomPlatformView?
    let opening: LoomRecord, frame: ModalFrame
    private(set) var isClosing = false
    let owner: Int
    private let source: (() -> LoomPlatformView?)?, region: (() -> LoomDocumentModal.Region?)?
    private var morph: LoomDocumentModalMorphing?
    private var monitor: LoomEventMonitor?
    private var host: ModalWindow { window.modals }
    private var parent: LoomPlatformView? { parentView ?? window.contentView }
    private var previous: (focus: LoomFocusReturn, owner: () -> AnyObject?)?
    private var guardsReturn = false
    private weak var held: LoomPlatformView?
    private var sourceHold: (id: Int, restore: () -> Void)?
    private var regionHold: ((Bool) -> Void)?
    private var regionLands = false
    private var start: (shape: Shape?, image: LoomPixelImage?)
    private var layerMotion: Double?
    private var reported: [Value] = []
    private var frameShown = CGRect.zero
    private var isWaiting = false
    private var isOpen: Bool { Self.sheets[owner] != nil }

    init(_ page: Page, _ view: any LoomPageView, over window: LoomPlatformWindow, covering parent: LoomPlatformView?) {
        Self.count += 1
        (self.page, self.window, parentView, owner) = (page, window, parent, Self.count)
        region = LoomModalMorphContext.currentRegion
        let button = region == nil ? LoomModalMorphContext.current : nil
        let pressed = region == nil && button == nil ? LoomModalMorphContext.consumeOwner() : nil
        source = button ?? pressed.map { view in { [weak view] in view } }
        identity = .list([window.modals.id, .int(owner), .int(1)])
        let bounds = (parent ?? window.contentView)?.bounds ?? view.bounds
        opening = window.modals.ask("sheet", [identity, .int(window.modals.number(parent)), view.value(of: "modal") ?? .null, .bool(view.value(of: "full")?.isTruthy == true),
            Hooks.rectValue(bounds), .double(Hooks.host.inset(window)), .bool(source != nil), .bool(region != nil)])
        frame = ModalFrame(view)
        view.frame = opening.frame("rect")
        frame.outline = opening.dimension("corner")
        frame.resize(to: view.bounds.size)
        view.runtime.set("motionStyle", .record(Hooks.metrics))
        if opening["preview"] == .bool(true) { view.allowsHitTest = { _ in false } }
        if opening["pointer"] == .bool(true) { passPointer() }
        view.onEmit = { [weak self] in _ = self?.route($0, $1) }
        view.onFrameSizeChange = { [weak self] _, size in
            guard let self, self.frame.resize(to: size) else { return }
            self.tell("resized", .double(size.width), .double(size.height))
        }
        #if !LOOM_PORTABLE
        view.onUnconsumedScrollWheel = { [weak view] _ in view?.hostHitTest == nil }
        #endif
        Self.sheets[owner] = { [weak self] in self }
        tell("opens", opening["blocks"] ?? .null)
        frame.onUpdate = { [weak self] in self?.updated() }
        page.onLeave = { [self] in leave() }
        bind()
    }

    deinit {
        guard isOpen else { return }
        gone()
        if !isClosing { NotificationCenter.default.post(name: Hooks.stackDidChange, object: window) }
        frame.page.removeFromSuperview()
    }

    private func passPointer() {
        frame.page.hostHitTest = { [weak page = frame.page] _, hit in hit().flatMap { $0 === page ? nil : $0 } }
    }

    private func fact(_ name: String) -> Value? { frame.field("modal", name) }
    private func tell(_ step: Value...) { page?.emit("modal", step) }

    private func asks(_ question: String) -> Value? {
        var answer: Value?
        page?.call("modal." + question, [], .action) { answer = try? $0.get() }
        return answer
    }

    func show() {
        frame.open()
        isWaiting = true
        updated()
    }

    private func updated() {
        report()
        if let morph, morph.isOpening, frame.boxFrame != frameShown { morph.retarget(to: frame.boxFrame, contentSize: frame.clipFrame.size) }
        frameShown = frame.boxFrame
        guard isWaiting, !isClosing, fact("wait") != .bool(true) else { return }
        isWaiting = false
        if opening["preview"] != .bool(true) { Hooks.host.arrowCursor() }
        present()
    }

    private func bind() {
        func handler(_ event: String, orElse missing: KeyHandlerResult) -> (() -> KeyHandlerResult)? {
            guard opening[event] == .bool(true) else { return nil }
            return { [weak self] in self?.route(event) ?? missing }
        }
        var keys = Keys(escape: handler("escape", orElse: .invokeNext), enter: handler("enter", orElse: .invokeNext), pointer: handler("pointer", orElse: .rejected))
        if opening["responder"] == .bool(true) { keys.responder = { [weak self] in self?.responder as? LoomPlatformResponder } }
        if case let .record(input) = opening["anyKey"] { keys.any = { [weak self] in self?.perform(input, []) ?? .rejected } }
        bind(keys)
        NotificationCenter.default.post(name: Hooks.stackDidChange, object: window)
    }

    private func bind(_ keys: Keys?) {
        monitor?.cancel()
        monitor = nil
        guard let keys else { Hooks.host.unbind?(window, frame.page); return }
        if let bind = Hooks.host.bind, let listener = page?.events { bind(window, frame.page, keys, listener) } else { listen(keys) }
    }

    private func listen(_ keys: Keys) {
        monitor = LoomPlatformView.input.monitor([.keyDown, .primaryDown, .secondaryDown]) { [weak self] event in
            guard let self, event.eventWindow === window else { return false }
            let answer = host.answer, id = identity
            if event.eventKind != .keyDown {
                if answer["finish"]?.asList?.contains(id) == true { keys.closingPress?() }
                return answer["keys"] == id && keys.pointer?() == .invoked
            }
            guard !window.isComposing else { return false }
            switch LoomKeyNames.navigation(event.keyCode) {
            case "escape": return answer["escape"] == id && keys.escape?() == .invoked
            case "return": return (answer["enter"] == id || answer["guard"] == id) && keys.enter?() == .invoked
            default: return answer["keys"] == id && keys.any?() == .invoked
            }
        }
    }

    @discardableResult
    private func route(_ event: String, _ arguments: [Value] = []) -> KeyHandlerResult {
        guard isOpen else { return .invokeNext }
        return perform(host.ask("route", [identity, .string(event), view("modal"), view("footer")]), arguments)
    }

    private func view(_ slot: String) -> Value { frame.value(slot) ?? .null }

    private func perform(_ input: LoomRecord, _ arguments: [Value]) -> KeyHandlerResult {
        guard isOpen, let action = input["action"]?.asString else { return .invokeNext }
        var answer: Value?
        switch action {
        case "ignore": break
        case "askEscape", "askReturn":
            answer = asks(action) ?? (isOpen ? nil : .bool(true))
            if answer != .bool(true), action == "askEscape" { route("rejected") }
        default: page?.emit(action, arguments)
        }
        if input["handBack"] == .bool(true), isClosing, guardsReturn { handBackKeyboard() }
        return answer == .bool(true) || input["consume"] == .bool(true) ? .invoked : answer == "next" ? .invokeNext : .rejected
    }

    private var responder: LoomFocusTarget? { Self.responder(in: frame.box) }

    private static func responder(in view: LoomPlatformView) -> LoomFocusTarget? {
        for child in view.subviews {
            if let page = child as? any LoomPageView { return page.firstTextInputResponder() as? LoomFocusTarget ?? page as? LoomFocusTarget }
            if let found = responder(in: child) { return found }
        }
        return nil
    }

    private static func keyboard(_ host: LoomFocusHost?) -> AnyObject? { (host as? any LoomPageView)?.documentTextInput ?? host }

    func contains(_ host: LoomFocusHost) -> Bool { host.isInside(frame.page) }

    private func reportFocus(saving: Bool = false) {
        let focus = window.currentFocus, owner = Self.keyboard(focus.host)
        if saving { previous = (focus, { [weak owner] in owner }) }
        let inside = focus.host.flatMap { focused in
            Self.live.filter { $0.window === window && $0.contains(focused) }.max { $0.owner < $1.owner }
        }
        let target = focus.host.map { Value.list([host.id, .int(host.number($0)), .int(host.number(owner))]) } ?? host.id
        host.ask("focus", [target, inside?.identity ?? .null])
    }

    private func handBackKeyboard() {
        reportFocus()
        let answer = host.ask("handBack", [identity, .bool(window.isKeyWindow)])
        bindClosing { .invoked }
        apply(answer)
    }

    private func bindClosing(enter: (() -> KeyHandlerResult)? = nil) {
        bind(nil)
        guard enter != nil || opening["preview"] != .bool(true) else { return }
        passPointer()
        bind(Keys(enter: enter, closingPress: { [weak self] in self?.finishClosing() }))
    }

    private func detach(closes: Bool = true) {
        guard isOpen else { return }
        let page = page
        bind(nil)
        tell("closed")
        gone()
        page?.onLeave = nil
        if closes { page?.close() }
    }

    private func report(appeared: Bool = false) {
        guard !isClosing else { return }
        let inset = Hooks.host.inset(window)
        let visible = appeared || reported.last == .bool(true)
        let covers = visible && parent.map { frame.hides($0.bounds.insetBy(dx: inset, dy: inset)) } == true
        let chrome: [Value] = [identity, .bool(frame.value("full")?.isTruthy == true), .bool(frame.value("blur")?.isTruthy == true),
                               .double(frame.value("dimAlpha")?.asDouble ?? 0), .bool(covers), .bool(frame.page.isHidden), .bool(visible)]
        guard chrome != reported else { return }
        reported = chrome
        host.ask("chrome", chrome)
    }

    private func leave() {
        guard !isClosing else { return }
        (isClosing, isWaiting) = (true, false)
        reportFocus()
        bindClosing()
        tell("closes")
        let animated = fact("animated") != .bool(false), common = animated && fact("morphs") != .bool(false)
        let plan = host.ask("close", [identity, .bool(window.isKeyWindow), .bool(common), .bool(LoomModalMorph.reduceMotion())])
        handOverDim(plan, closing: true, animated: animated)
        apply(plan)
        guardsReturn = plan["guardReturn"] == .bool(true)
        NotificationCenter.default.post(name: Hooks.stackDidChange, object: window)
        if plan["stored"] == .bool(true), let landing = landing(plan) {
            if landing.live == nil { frame.play("dismiss", [.string("morph"), .null]) }
            startMorph(landing.shape, image: landing.image, liveControl: landing.live) { [weak self, frame] in
                guard let self else { return frame.page.removeFromSuperview() }
                guard landing.live == nil else { return finishClosing() }
                let chrome = frame.windowMotion.filter { $0.carrier == "chrome" }, page = page
                detach(closes: false)
                frame.play("dismiss", [.string("morphEnd"), .null], moving: chrome, holdsLastFrame: true) { [frame] in
                    frame.page.removeFromSuperview()
                    page?.close()
                }
            }
            return
        }
        if regionLands {
            morph?.cancel()
            morph = nil
        }
        let leave = { [weak self, frame] in
            frame.page.removeFromSuperview()
            self?.detach()
        }
        guard animated else { return DispatchQueue.main.async(execute: leave) }
        frame.play("dismiss", [.string("common"), layerMotion.map(Value.double) ?? .null], moving: frame.windowMotion, holdsLastFrame: true, completion: leave)
    }

    private func finishClosing() {
        morph?.cancel()
        morph = nil
        frame.page.removeFromSuperview()
        detach()
    }

    private func gone() {
        if isClosing { reportFocus() }
        let answer = host.ask("gone", [identity, .bool(window.isKeyWindow)])
        apply(answer)
        Self.sheets[owner] = nil
        if !isClosing { handOverDim(answer, closing: true, animated: false) }
    }

    private func apply(_ answer: LoomRecord) {
        if answer["release"]?.asInt != nil {
            sourceHold?.restore()
            sourceHold = nil
        }
        if answer["restore"]?.asList != nil, let previous, let owner = previous.owner(), let target = previous.focus.target(in: window, allowing: {
            Self.keyboard($0) === owner && host.sheet(host.answer["top"])?.contains($0) != false
        }) { _ = window.focus(target) }
        if case let .bool(hold) = answer["regionHold"] {
            regionHold?(hold)
            if !hold { regionHold = nil }
        }
    }

    private func handOverDim(_ answer: LoomRecord, closing: Bool, animated: Bool) {
        guard let frame = host.sheet(answer["dimmed"])?.frame else { return }
        frame.play("handOver", [.bool(closing), frame.value("dimAlpha") ?? .null, Hooks.dimDuration(closing: closing, animated: animated)])
    }

    private func origin(_ plan: LoomRecord) -> Origin? {
        if plan["source"] == .bool(true), let view = source?(), Hooks.offersMorph(view, view.bounds, in: window, held: view === held) {
            let shape = Hooks.host.controlShape(view)
            return (view, (view.bounds, shape.radius, shape.corners), nil)
        }
        guard plan["region"] == .bool(true), let region = region?(), Hooks.offersMorph(region.view, region.rect, in: window) else { return nil }
        return (region.view, (region.rect, region.cornerRadius, LoomModalMorph.allCorners), region)
    }

    private func place(_ origin: Origin, _ rect: CGRect? = nil) -> Shape {
        (frame.page.convert(rect ?? origin.shape.rect, from: origin.view), origin.shape.radius, origin.shape.corners)
    }

    private func landing(_ plan: LoomRecord) -> (shape: Shape, image: LoomPixelImage?, live: (layer: LoomPlatformLayer, host: LoomPlatformView)?)? {
        let origin = origin(plan), live = origin?.region?.landingLayer, size = frame.box.frame.size
        let asks = live != nil && Hooks.planner.evaluate("modalLive", [.bool(regionLands), .double(size.width), .double(size.height)])["ask"] == .bool(true)
        let layer = asks ? live?() : nil
        let answer = host.ask("landing", [identity, .list([origin != nil, live != nil, layer != nil, start.shape != nil, start.image != nil].map(Value.bool))])
        apply(answer)
        let target = answer["landing"]?.asString
        if target == "picture" { return start.shape.map { ($0, start.image, nil) } }
        guard let origin, target == "live" || target == "shape" else { return nil }
        return target == "live" ? (place(origin), nil, layer.map { ($0, origin.view) }) : (place(origin), start.image, nil)
    }

    private func startMorph(_ shape: Shape, image: LoomPixelImage?, liveControl: (layer: LoomPlatformLayer, host: LoomPlatformView)? = nil, onClose: (() -> Void)? = nil) {
        let opening = onClose == nil
        let box = frame.page.visualStyle(ofElement: "modal.container"), style = box.flatMap { $0.borderWidth > 0 ? $0 : nil }
        let border = style?.borderColor.map { frame.page.theme.color($0, default: "clear") }.flatMap { $0.alpha > 0 ? $0 : nil }
        let radius = box.map { LoomCornerGeometry($0.corners, fallback: $0.cornerRadius)?.uniform ?? $0.cornerRadius }
        let previous = opening ? nil : morph
        previous?.cancel()
        frame.isMorphing = true
        frame.set(["morphing": .bool(true)])
        let restore = { [weak frame] (view: LoomPlatformView) in
            guard let frame else { return }
            frame.isMorphing = false
            frame.reattach(view)
            frame.set(["morphing": .bool(false)])
        }
        morph = Hooks.host.morph(.init(opening: opening, host: frame.page, liveContent: frame.box, restore: restore,
            image: image, background: box?.background.map { frame.page.theme.color($0, default: "clear") }, borderWidth: border == nil ? 0 : style?.borderWidth ?? 0, borderColor: border,
            cornerRadius: radius ?? Hooks.metrics.dimension("morphCorner"), controlCornerRadius: shape.radius, controlCorners: shape.corners,
            control: shape.rect, modal: frame.boxFrame, liveControl: liveControl, startingFrame: previous?.presentedOpeningFrame, completion: { [weak self] in
                self?.morph = nil
                onClose?()
            }))
        if morph == nil {
            if opening { restore(frame.box) } else { frame.isMorphing = false }
        }
    }

    private func present() {
        guard let parent else { return }
        let root = frame.page, kind = Value.string(opening.layoutName("motion")), animated = opening["animated"] == .bool(true)
        let plan = host.ask("present", [identity, kind, .bool(LoomModalMorph.reduceMotion()), Hooks.layerDuration.map(Value.double) ?? .null])
        guard !plan.isEmpty else { return }
        let origin = origin(plan), button = origin?.region == nil ? origin?.view : nil
        let shared = button.flatMap { button in Self.live.first { $0.held === button }?.sourceHold }
        let floating = parent.subviews.filter(Hooks.host.floatsAbove).map { Value.int(host.number($0)) }
        report()
        reportFocus(saving: true)
        let answer = host.ask("ready", [identity, button.map { _ in .int(shared?.id ?? owner) } ?? .null, fact("focus") ?? .bool(true), .list(floating),
                                        Hooks.rectValue(parent.bounds), .double(Hooks.host.inset(window))])
        guard !answer.isEmpty else { return }
        root.frame = answer.frame("rect")
        frame.outline = answer.dimension("corner")
        tell("appears")
        if root.hasPendingUpdate {
            ModalFrame.joinRunLoopCommit()
            root.updateNow()
        }
        frame.box.frame = frame.boxFrame
        layerMotion = plan["layer"]?.asDouble
        let above = answer["insertBefore"]?.asInt.flatMap { id in Self.sheets[id]?()?.frame.page ?? parent.subviews.first { host.number($0) == id } }
        let reveal = Hooks.host.prepare([root]) {
            parent.addSubview(root, positioned: above == nil ? .above : .below, relativeTo: above)
            handOverDim(answer, closing: false, animated: animated)
        }
        let grows = answer["motion"]?.asString
        if let origin, grows == "grow" || grows == "region" {
            start.image = button.map { LoomModalMorph.controlImage($0) } ?? LoomModalMorph.controlImage(origin.view, rect: origin.shape.rect)
            start.shape = origin.region?.landingLayer == nil ? place(origin) : nil
            startMorph(place(origin, button.map { LoomModalMorph.displayedBounds($0) }), image: start.image)
        } else if grows == "snapshot", let snapshot = LoomModalMorphContext.consumeSnapshot() {
            startMorph((root.convert(window.rect(fromScreen: snapshot.screenRect), from: nil), 0, LoomModalMorph.allCorners), image: snapshot.image)
        }
        regionHold = grows == "region" ? origin?.region?.onHold : nil
        let started = host.ask("started", [identity, .bool(morph != nil), .bool(regionHold != nil)])
        regionLands = origin?.region?.landingLayer != nil && started["regionHold"] == .bool(true)
        if morph != nil, grows == "grow", let button {
            (held, sourceHold) = (button, shared)
            if let id = started["hide"]?.asInt { sourceHold = (id, Hooks.hideSource(button)) }
        }
        apply(started)
        if case let .bool(takes) = answer["takeFocus"], !takes || asks("askFocus") != .bool(true) {
            window.makeFirstResponder(takes ? responder as? LoomPlatformResponder : nil)
        }
        if !animated { tell("appeared") }
        reveal()
        guard animated else { return report(appeared: true) }
        let enter = Hooks.styled("enterSheet", [kind, .bool(frame.value("full")?.isTruthy == true), .bool(morph == nil && plan["ordinary"] == .bool(true)),
            .bool(frame.value("blur")?.isTruthy == true), opening["from"] ?? .null, Hooks.rectValue(frame.box.frame)])
        frame.play("present", [enter["body"] ?? .null, layerMotion.map(Value.double) ?? .null], moving: frame.windowMotion) { [weak self] in
            guard let self, !isClosing else { return }
            tell("appeared")
            report(appeared: true)
        }
    }
}
