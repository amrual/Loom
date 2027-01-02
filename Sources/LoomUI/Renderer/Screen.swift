import CLoomBridge
import LoomBridge
import CLoomHost
import Foundation
@_spi(LoomDesktop) import LoomCompiler
import LoomCore
import LoomCoreAnimation
import Loom3D
import LoomAudio
import LoomSpelling
@_spi(LoomDesktop) import LoomUI

public final class Screen: LoomRuntimeDelegate, LoomFrameDriver {
    private typealias DisplayPage = (handle: UInt64, children: [(String, UInt64, UInt32, Bool)])
    var hostedPage: RustHostedPage?
    var focusPulses: [(target: ElementLink, start: Double)] = []
    private var rustLook: (page: UInt64, at: CGPoint, changes: Int, scroll: Int, held: UInt32??)?
    public private(set) var drawsRustPage = false
    public var focused: Element? { drawsRustPage ? hostedPage?.keyTarget ?? hostFocusTarget : hostFocusTarget }
    var isRustTyping: Bool { typing.typist === self }
    var hasMarkedInput: Bool { Self.composesInRust }
    static weak var placingRustPage: Screen?
    weak var rustDragWindow: LoomRenderWindow? {
        didSet { if let oldValue, oldValue !== rustDragWindow { oldValue.perform { oldValue.dragText("") } } }
    }
    var rustDropPage: RustHostedPage?
    static var rustResourceOwner: Screen? { (placingRustPage ?? RenderWindows.current.screen)?.resourceOwner(loom_host_page_image_child()) }
    func requestModel(_ name: String, _ ticket: UInt64) {
        func deliver(_ data: Data?) {
            guard let data, !data.isEmpty, data.count <= 128 << 20,
                  loom_ca_scene_asset(ticket, 0, 0, [UInt8](data), data.count) else { return }
            DispatchQueue.main.async { requestHostFrame(208) }
        }
        if let data = scenes?.models?.modelPayloadData(named: name) { return deliver(data) }
        guard trust == .app else { return }
        Loom3D.modelLoader?(name, deliver)
    }

    private func resourceOwner(_ handle: UInt64) -> Screen? {
        if handle == 0 || hostedPage?.handle == handle { return self }
        return nested.values.lazy.compactMap { $0.resourceOwner(handle) }.first ?? raised.values.first { $0.presented != nil && $0.screen.hostedPage?.handle == handle }?.screen
    }
    private(set) var fallbackReason: String?
    private var leafPage = false
    private var rustWheelMoves = false
    private(set) var wheelRoll: CGPoint?
    private var rustPageTime: (shown: Double, at: Double)?
    var rustPageNow: Double { rustPageTime.map { $0.shown + clock.uptime() - $0.at } ?? clock.now }

    private func decline(_ reason: String, reported: Bool = false) -> Bool {
        if !reported && fallbackReason != reason { loom_host_page_fallback(String(hostedPage?.handle ?? runtime.handle?.id ?? 0), reason) }
        (rustDragWindow, fallbackReason) = (nil, reason)
        return false
    }

    var emojiItems: [InlineEmoji.Item] = []

    private func visitPages(_ visit: (Screen) -> Void) {
        visit(self)
        for child in nested.values where child.drawsRustPage { child.visitPages(visit) }
    }

    private func place(_ page: DisplayPage, _ size: CGSize, scale: Double, time: Double, on canvas: Canvas) -> Bool {
        let previous = Screen.placingRustPage
        Screen.placingRustPage = self
        defer { Screen.placingRustPage = previous }
        loom_host_page_begin_at(time, hostedPage != nil && painter.holdsContent, hostedPage != nil && painter.scrollPlanes.contains(.view),
                                UInt32(raisedScrolls.count), scenes != nil, scenes != nil && !GlassHost.capturing && !clock.usesRecordedTime)
        for (name, (dust, blink)) in wordLayers {
            if let (ink, time) = blink, !isReadSecretly {
                loom_host_page_blink(name, ink, time.lowerBound - clock.mediaOffset, time.upperBound - time.lowerBound)
            }
            guard let layer = dust, let ink = layer.contentsTint.flatMap(Ink.init) else { continue }
            let now = layer.time()
            for word in layer.words {
                let r = word.rect
                _ = loom_host_page_dust(name, layer.bounds.width, layer.bounds.height, ink.packed, now, r.minX, r.minY, r.width, r.height, word.births, UInt64(word.seed), word.from, word.until, layer.isFrozen)
            }
        }
        guard page.children.allSatisfy({ loom_host_page_child($0, $1, $2, $3) }) else { return decline("invalid hosted page") }
        for (name, layer) in raised.sorted(by: { $0.key > $1.key }) where layer.presented != nil && layer.screen.permitsPresentation {
            guard let part = layer.presented, let source = layer.screen.hostedPage, let handle = source.handle, let root = source.handles([part.element]).first else { continue }
            let frame = part.element.layoutFrameInRoot
            loom_host_page_presented_scene(name, handle, UInt64(truncatingIfNeeded: root.id), part.origin.x, part.origin.y, frame.minX, frame.minY, part.isForeground)
        }
        visitPages { child in
            guard let handle = child === self ? page.handle : child.hostedPage?.handle else { return }
            child.hostingView?.media(on: handle) { id, slot in
                if PictureSlot.generation(slot) != nil { loom_host_page_child_ready(child === self ? 0 : handle, id) }
            }
        }
        let tip = parent == nil ? tooltip : nil
        if parent == nil { closeStaleMenu() }
        let placement = loom_host_page_place(page.handle, Float(size.width), Float(size.height), Float(scale), Float(canvas.t.tx), Float(canvas.t.ty),
                                    Float(canvas.t.zoom ?? canvas.t.a), min(1, max(0, canvas.alpha)), false, paintsBackground ? background.packed : 0,
                                    tip?.text ?? "", Double(tip?.at.x ?? 0), Double(tip?.at.y ?? 0),
                                    tip?.palette.ink(.token("tooltipText"), "text").packed ?? 0,
                                    tip?.palette.ink(.token("tooltip"), "background").packed ?? 0,
                                    tip?.palette.ink(.token("tooltipBorder"), "separator").packed ?? 0)
        (pageGuarded, mediaPlayed) = (placement.guarded, placement.played)
        if parent == nil, !placement.menu { painter.menu = nil }
        return placement.success || decline("display or native resource unavailable", reported: true)
    }

    private var raisedScrolls: ArraySlice<Int> { hostedPage?.raisedScrolls.prefix(28) ?? [] }

    private func drawRustPage(_ size: CGSize, scale: Double, time: Double, canvas: Canvas) -> Bool {
        defer { if parent == nil { RenderWindows.current.shield(!drawsRustPage || showsGuarded) } }
        (drawsRustPage, leafPage, rustPageTime) = (false, false, nil)
        guard permitsRustDisplay else { return decline("protected surface") }
        guard canvas.t.isEven else { return decline("canvas transform") }
        guard let page = prepareRustPage(size, scale, time) else { return false }
        (painter.time, rustPageTime) = (time, (time, clock.uptime()))
        if rustWheelMoves {
            rustWheelMoves = inputRustPage(at: .zero, events: [[.int(23), .bool(hostBounces)], [.int(24), .bool(Self.endsScrollAtRest)], [.int(10)]]).consumed
            if let wheelRoll {
                drawsRustPage = true
                hoverAfterScroll(wheelRoll)
                if !rustWheelMoves { self.wheelRoll = nil }
                drawsRustPage = false
                if hostedPage != nil, runtime.hasPendingChanges, let reason = updateHostedPage(size, scale: scale, time: time) { return decline(reason) }
            }
            if rustWheelMoves { RenderWindows.current.redraw(46) }
        }
        _ = dressByState()
        visitPages { $0.images.beginFrame() }
        defer { visitPages { $0.images.endFrame(); $0.hostingView?.didDrawEmoji() } }
        guard place(page, size, scale: scale, time: time, on: canvas) else { return false }
        visitPages { if $0.holdsOldSecrets, !$0.runtime.hasPendingChanges { $0.holdsOldSecrets = false } }
        (fallbackReason, drawsRustPage, awaitsFrame) = (nil, true, false)
        if frameRoot === self, flights != nil || painter.menu != nil {
            flights?.placeStills(on: canvas, in: self)
        }
        if let wake = painter.wake { RenderWindows.current.wake(after: wake) }
        leafPage = page.children.isEmpty
        LoomFrames.pump()
        for child in nested.values where child.scenes != nil && child.hostedPage?.readMotion() == true && child.hostedPage?.isMoving == true { redraw(47) }
        if let scenes, let hostedPage {
            _ = hostedPage.readMotion()
            scenes.finish(moving: hostedPage.isMoving)
        }
        let synced = runtime.hasPagers && hostedPage?.syncPagers() == true
        if synced { hostingView?.advanceScrolling() }
        if hostedPage?.isMoving == true || hostedPage?.needsHostTexts == true || synced { redraw(48) }
        finishRustPointer(time)
        drawnDue = clock.next
        visitPages { page in if let due = [page.clock.next, page === self ? flights?.next : nil].compactMap({ $0 }).min() { RenderWindows.current.wake(after: max(0, due - page.clock.advanced), reason: 102) } }
        return true
    }

    private func bindPrivateText(_ time: Double) {
        guard !type.secrets.isEmpty, let page = runtime.handle?.id else { return }
        (type.privatePage, painter.time) = (page, time)
        if loom_text_private_end_frame(page, time, parent == nil, hostedPage?.hasLeavingViews == true) { redraw(49) }
    }

    private func prepareRustPage(_ size: CGSize, _ scale: Double, _ time: Double) -> DisplayPage? {
        painter.resetWake()
        if document.uses(.physics, .game), !setPhysicsBudget() { return nil }
        if let reason = updateHostedPage(size, scale: scale, time: time) { _ = decline(reason); return nil }
        guard let handle = hostedPage?.handle else { _ = decline("hosted page lost"); return nil }
        rustPageTime = (time, clock.uptime())
        if let next = takeFocusReveal() { hostedPage?.revealFocus(next) }
        guard hostedPage?.framesCurrent == true || hostedPage?.wheelFrames == true || runtime.adoptFrames(runtime) else { _ = decline("host frames unavailable"); return nil }
        if let held = bar.held, !fieldIsVisible(held) { bar.letGo() }
        if liveScrollRests { endLiveScroll() }
        if painter.flights?.update(self) == true || runtime.hasPendingChanges {
            if let reason = updateHostedPage(size, scale: scale, time: time) { _ = decline(reason); return nil }
            guard hostedPage?.framesCurrent == true || hostedPage?.wheelFrames == true || runtime.adoptFrames(runtime) else { _ = decline("host frames unavailable"); return nil }
        }
        if hostedPage?.wheelFrames != true { hostedPage?.framesCurrent = true }
        bindPrivateText(time)
        endStoppedInput()
        if let page = hostedPage { checkSpelling(page) }
        if document.uses(.physics) { painter.bodies = hostedPage }
        if document.uses(.pointerTransform) { hostTilt([]) }
        var children: [(String, UInt64, UInt32, Bool)] = []
        if embedded != nil || !inLayers.isEmpty || !nested.isEmpty {
            (nestedBefore, nested) = (nested, [:])
            for item in runtime.projectedMedia {
                let name = Painter.source(item), layer = inLayers[name]
                guard nested[name] == nil, layer != nil || embedded != nil,
                      layer != nil && document.hasScrollPaths || reach(item).isVisible,
                      let child = layer ?? embedded?(name), !child.isDrawn(with: frameRoot ?? self) else { continue }
                prepare(child, for: item)
                child.beginFrame(seat(child, in: item), scale: scale, time: time, rootScreen: frameRoot ?? self, number: frameNumber)
                defer { child.drawing = false }
                (child.drawsRustPage, child.leafPage, child.rustPageTime) = (false, false, nil)
                guard child.permitsRustDisplay, let result = child.prepareRustPage(child.size, scale, time) else { continue }
                (nested[name], child.drawsRustPage) = (child, true)
                child.answerRustWishes()
                child.leafPage = result.children.isEmpty
                children.append(contentsOf: result.children)
                children.append(("\u{1f}\(handle):\(name)", result.handle, child.paintsBackground ? child.background.packed : 0, false))
                for (slot, owner) in lifted where parent == nil && owner === child { children.append(("\u{1e}\(result.handle):1:\(slot)", 0, 0, false)) }
                for (slot, layer) in raised where layer.screen === child && layer.presented == nil && parent == nil {
                    guard let part = child.pagePart(layer.plane) else { continue }
                    children.append(("\u{1e}\(result.handle):\(part):\(slot)", 0, 0, false))
                }
            }
        }
        for (name, layer) in raised where layer.presented?.isForeground == false && layer.screen.beganNumber != frameNumber {
            let child = layer.screen
            child.beganNumber = frameNumber
            if !child.isDrawn(with: frameRoot ?? self) {
                if !child.permitsPresentation { child.bindPrivateText(time); continue }
                supplyPresentedWall(child)
                guard child.updateHostedPage(child.size, scale: scale, time: time) == nil else { continue }
                if child.presentsMedia, let id = child.hostedPage?.handle { children.append(("\u{1f}\(handle):\(name)", id, 0, true)) }
            }
            if let wake = child.hostedPage?.nextWake { child.painter.asksFrame(wake) }
        }
        if parent == nil && pinsLag { painter.again(0) }
        if let wake = hostedPage?.nextWake { RenderWindows.current.wake(after: wake, reason: 103) }
        if let wake = painter.wake { RenderWindows.current.wake(after: wake) }
        return (handle, children)
    }

    private func seat(_ child: Screen, in item: Element) -> CGSize {
        let place = window(item), inner = Painter.inner(CGRect(origin: .zero, size: item.frame.size), item.style.padding)
        switch child.inputOrigin {
        case .pinned where child.hostElement === item &&
            (pressedChild === child || wheelPath.taker === child || wheelPath.taker != nil && wheelPath.screens.contains { $0 === child }): break
        default: child.inputOrigin = .layout(place.apply(.zero))
        }
        (child.parent, child.hostElement) = (self, item)
        child.placement = Affine.translation(inner.minX, inner.minY).then(place).then(placement)
        return inner.size
    }

    private func finishRustPointer(_ time: Double) {
        hostedPage?.finishRowLift()
        for child in nested.values where child.drawsRustPage { child.finishRustPointer(time) }
        yieldToRow()
        pendingRowPress?()
        pendingRowPress = nil
        let moving = hostedPage?.isMoving == true
        if let pointer, nested.isEmpty { followCursor(pointer, scrolling: true) }
        finishPointer(at: time, places: (runtime.changeCount, hostedPage?.scrollGeneration ?? 0, nil, moving), drawsAgainSoon: moving)
    }

    @discardableResult
    func hostedPointer(_ events: [[Value]], at p: CGPoint, modifiers: UInt32, keepsFocus: Bool = false) -> Bool {
        if rustHoldsRow || rustDragWindow != nil || events.first?.first == .int(6) && isRustTyping, runtime.hasPendingChanges { hostedPage?.follow() }
        if let kind = events.first?.first?.asInt, kind == 0 || kind == 1 { releasedRow = kind == 1 && isLiftingRow }
        let tab = rustHoldsTab, modifiers = modifiers | UInt32(Self.pointerModifiers(modifiers).rawValue)
        let moves = events.first?.first == .int(6) && !Self.pressesRustField
        if moves || [.int(0), .int(1), .int(7)].contains(events.first?.first) || tab || events.first?.first == .int(2) && document.uses(.onTextAction) || events.first?.first != .int(0) && isLiftingRow || events.first?.first == .int(12), var event = events.first, events.count == 1 {
            let kind = event.first?.asInt ?? -1
            if [0, 1, 7].contains(kind) { cancelLongPress() }
            if kind == 0 { longPress = {} }
            if kind == 0 {
                let missed = missedLayers(p)
                let top = hostingView?.requiresTopmostPressTarget.flatMap { check in hostedPage?.target([.string("tap"), .double(p.x), .double(p.y)]).map(check) } == true
                if keepsFocus || top || !missed.isEmpty { event += [.bool(false), .bool(top), .bool(keepsFocus)] + (missed.isEmpty ? [] : [.list(missed)]) }
            }
            hostedPage?.ready(for: kind)
            if kind == 0, let heard = hostActivation, let e = hostedPage?.target([.string("tap"), .double(p.x), .double(p.y)]) { heard(e) }
            guard let flags = pagePointer(event, p, modifiers) else { return false }
            if kind == 0 { swipePress = flags & 4 != 0 }
            if kind == 0, hostedPage?.keyTarget != nil { hostedPage?.followKeys() }
            return hostedPage?.readMotion() == true && tab
        }
        guard drawsRustPage else { return false }
        var routed = events
        if events.first?.first == .int(0) {
            let missed = missedLayers(p)
            let top = hostingView?.requiresTopmostPressTarget.flatMap { check in hostedPage?.target([.string("tap"), .double(p.x), .double(p.y)]).map(check) } == true
            if keepsFocus || !missed.isEmpty || top { routed[0].append(.list([.bool(keepsFocus), .list(missed), .bool(top)])) }
        }
        guard let data = hostedPage?.send(routed, at: p, modifiers: modifiers, activation: hostActivation), data.count >= 9 else { return false }
        if events.first?.first == .int(0) { swipePress = data[4] & 4 != 0 }
        let end = 9 + 5 * (0..<4).reduce(0) { $0 | Int(data[5 + $1]) << (8 * $1) }
        guard end < data.count else {
            if swipePress { redraw() }
            return false
        }
        if end > 9 { awaitsFrame = true }
        redraw(50)
        guard data[end] == 3 else { return data[end] == 2 && receiveRust(data, at: end + 1) }
        var offer = LoomRustReader(data, start: end + 1)
        offerDrag(offer.text())
        return false
    }

    private func offerDrag(_ text: String?) {
        guard let text, !text.isEmpty else { rustDragWindow = nil; return publishRustField() }
        rustDragWindow = RenderWindows.current
        RenderWindows.current.dragText(text)
    }

    func followCursor(_ p: CGPoint, scrolling: Bool = false, pressing: Bool = false) {
        guard !swipePress, !isUnderMenu, hearsPointer, let page = hostedPage, let id = page.handle else { return }
        if scrolling { pointer = p }
        if !page.wheelFrames, heldCursor != nil, runtime.hasPendingChanges { wakeHostedPage() }
        if !pressing, let rustLook, rustLook == (id, p, runtime.changeCount, page.scrollGeneration, heldCursor), shownCursor != nil, !page.isMoving || page.scrolling || page.wheelFrames { return }
        guard let look = PageLook(self, at: p) else { return }
        let flags = look.flags
        let resolved: UInt32?? = heldCursor ?? .some(flags & 2 == 0 ? pointerCursor?(p).map(CursorName.kind) ?? look.cursor : look.cursor)
        if pressing { heldCursor = resolved; return }
        if page.wheelFrames || runtime.hoverHandlers && (flags & 4 != 0 || !page.scrolls.isEmpty), !painter.bar.isFrozen, parent?.pressedChild == nil, heldCursor == nil {
            if scrolling, flags & 1 != 0 { hostedPointer([[.int(2), .double(p.x), .double(p.y), .null, .bool(true)]], at: p, modifiers: scrollModifiers) }
            (painter.hoverColored, painter.hoverContent) = (look.color, look.content)
            aimTooltip(at: p, look)
        }
        rustLook = (id, p, runtime.changeCount, page.scrollGeneration, heldCursor)
        shownCursor = resolved
        RenderWindows.current.show(cursor: pointerCursorKind)
    }

    private func hostedMove(_ p: CGPoint, held: Bool, modifiers: UInt32) -> Bool {
        if held {
            guard pressedChild == nil else { return false }
            let x = Value.double(p.x), y = Value.double(p.y)
            let due = rustHoldsRow && clock.now >= (hostedPage?.deadline ?? .infinity)
            hostedPointer([[.int(6), x, y, .double(Double(pressSlop))]], at: p, modifiers: modifiers)
            if due, heldElement?.reorderableRow?.loop.style.hold == true { yieldToRow() }
            return rustHoldsTab
        }
        guard drawsRustPage, hostedPage != nil, !rustHoldsRow, !hearsSwiftPointer, hostTooltip(p) == nil, !tooltips.isAimed else { return false }
        if bar.shown != nil { _ = showBar(barHits(at: p)) }
        hostedHover(p, content: false, modifiers: modifiers)
        releaseOutsideGlass()
        pointer = p
        return true
    }

    var followsWheelHover: Bool { rustLook?.changes == runtime.changeCount }
    var usesWheelFrames: Bool { drawsRustPage && hostedPage?.wheelFrames == true }

    private var hearsSwiftPointer: Bool {
        !nested.isEmpty || hoveredChild != nil || scenes != nil || document.uses(.physics, .tooltip, .selectable) || [.chartPreview, .chartLegend, .segments].contains { document.has($0) }
    }

    var needsSwiftLayout: Bool { scenes != nil || runtime.hasBusy || runtime.hasGeometryBindings || document.uses(.onChangeOf, .onAppear, .onDisappear) }

    var usesRustWheel: Bool { loomRustControls && !document.uses(.pager) || !document.uses(.reveal, .onSwipe) }

    func wakeHostedPage(byWheel: Bool = false) {
        guard drawsRustPage, let hostedPage, !byWheel || !painter.isStage && (!leafPage || !usesRustWheel || runtime.scrollHandlers) else { return }
        if needsSwiftLayout, !hostedPage.holdsLists { return hostedPage.followSwipes() }
        if runtime.hasPendingChanges { hostingView?.hostIsBehind = true }
        if !runtime.lazyForEaches.isEmpty { keepElements() }
        hostedPage.wake { _ = layout(in: shownSize) }
        endStoppedInput()
    }

    public func wakeForReading() { if frameRoot?.drawing != true || !usesWheelFrames || runtime.hasPendingChanges { wakeHostedPage() } }

    var rustHoldsTab: Bool { hostedPage?.hasTab == true }
    var rustHoldsRow: Bool { drawsRustPage && hostedPage?.hasRow == true }
    var isLiftingRow: Bool { drawsRustPage && hostedPage?.hasLiftedRow == true }
    func pathOpacity(_ e: Element) -> Double? { drawsRustPage ? hostedPage?.shownOpacity(of: e) ?? 0 : nil }
    func indicator(_ e: Element) -> Double { drawsRustPage ? hostedPage?.shownOpacity(of: e, indicator: true) ?? 0 : painter.indicator(e) }


    private var rustWheelPoint: CGPoint?, rustTurnedAt = -Double.infinity

    @discardableResult
    func endRustWheel(_ phase: Int, velocity: CGPoint = .zero) -> Bool {
        defer { (rustWheelPoint, rustTurnedAt, wheelPath.holdsRust) = (nil, -.infinity, false) }
        cancelScrollEnd?()
        cancelScrollEnd = nil
        guard let p = rustWheelPoint else { return false }
        return turnRustPage(p, dx: 0, dy: 0, precise: true, phase: phase, velocity: velocity) == true || wheelIsPulled
    }

    func turnRustPage(_ p: CGPoint, dx: Double, dy: Double, precise: Bool, routed: Bool = false, heard: Bool = false, phase: Int = 0, momentum: Int = 0, velocity: CGPoint = .zero) -> Bool? {
        let begins = phase == 0 && momentum == 0
        let line = precise ? 1 : Self.wheelLineHeight
        let heard = heard || precise && cancelScrollEnd != nil
        func wheel() -> [Value] {
            return [.int(3), .double(Double(p.x)), .double(Double(p.y)), .double(dx / line), .double(dy / line), .int(phase), .int(momentum), .bool(precise), .int(Int(Self.pointerModifiers(scrollModifiers).rawValue)), .bool(painter.swipes.isInverted())]
        }
        if !drawsRustPage {
            guard !shown, permitsRustDisplay, heard || phase != 0 else { return nil }
            if hostedPage == nil, updateHostedPage(shownSize, scale: scale, time: clock.now) != nil { return nil }
        }
        guard routed || usesRustWheel || phase != 0 || momentum != 0, hostedPage?.settle() == true else { return nil }
        if !routed, phase == 0, momentum == 0, canTurnPager(dx: dx, dy: dy) { wakeHostedPage(); return nil }
        if begins, !heard, refusesWheel?(p, HostWheel(dx: dx, dy: dy, precise: precise)) == true { return true }
        if begins, documentLiveScroll != nil, liveScrollIsGesture != precise { endLiveScroll() }
        if momentum != 0, runtime.hasPendingChanges { hostedPage?.follow() }
        let before = hostedPage?.scrolls
        var answer = wheelRustPage(wheel(), at: p, dx: dx, dy: dy, precise: precise, velocity: velocity)
        if answer.moved {
            rowsChanged?()
            if let place = hostedPage?.turnedList, let list = place.element, list.kind == .scroll {
                userScrolled()
                if observesLiveScroll { scrollLive(on: list, precise: precise) }
            }
        }
        if begins { glideOwner = .page }
        (rustWheelMoves, wheelRoll) = (true, precise ? nil : p)
        if precise || !painter.swipes.tracks { rustWheelPoint = begins && precise ? p : nil }
        if begins, precise, heard {
            gestures.scrollPoint = p
            cancelScrollEnd?()
            cancelScrollEnd = Self.endsScrollAtRest && !top.scrollingByTouch ? clock.schedule(scrollRouter.gestureTimeout) { [weak self] in self?.endRustWheel(8) } : {}
        }
        if hostedPage?.usesSwipes == true {
            hostedPage?.followSwipes()
            if precise, painter.swipes.tracksRow { answer.consumed = true }
            if painter.swipes.tracksReveal { claimedWheel?(p, HostWheel(dx: dx, dy: dy, precise: precise)) }
        }
        if begins, precise, !heard, answer.consumed || answer.moved {
            wheelPath.holdsRust = true
            if let element = glideTarget?.element, element.kind == .scroll { Self.touchedScroll = element }
        }
        if answer.moved || heard && phase == 0 || begins && pointer != p { hoverAfterScroll(p) }
        if momentum != 0, !answer.consumed, documentLiveScroll != nil { endLiveScroll() }
        if precise, answer.consumed || answer.moved { rustTurnedAt = clock.now }
        if answer.consumed || answer.moved { RenderWindows.current.redraw(51) }
        guard !answer.consumed, momentum == 0, answer.moved, let before, let hostedPage else { return answer.consumed }
        return !before.elementsEqual(hostedPage.scrolls) { $0.instance == $1.instance && $0.offset == $1.offset }
    }

    /// A wheel that nothing above this embedded page took is pulled as a stretch in the list that Rust draws.
    func stretchRustPage(_ p: CGPoint, by delta: Double, vertical: Bool) -> Bool {
        guard drawsRustPage, usesRustWheel, hostedPage?.settle() == true else { return false }
        _ = inputRustPage(at: p, events: [[.int(23), .bool(hostBounces)], [.int(24), .bool(Self.endsScrollAtRest)], [.int(25), .double(Double(p.x)), .double(Double(p.y)), .double(delta), .bool(vertical)]])
        (rustWheelMoves, rustWheelPoint) = (true, p)
        RenderWindows.current.redraw(51)
        return true
    }

    private func canTurnPager(dx: Double, dy: Double) -> Bool {
        guard hostedPage != nil, runtime.hasPagers, clock.now - rustTurnedAt > scrollRouter.gestureTimeout else { return false }
        return abs(dx) > abs(dy) || holdsPagingAxis
    }

    @discardableResult
    func rollRustWheel(stopping: Bool = false) -> Bool {
        guard rustWheelMoves, stopping || wheelRoll != nil, hostedPage?.settle() == true else { return false }
        let event: [Value] = stopping ? [.int(9), .bool(false)] : [.int(10)]
        let rolls = inputRustPage(at: .zero, events: [event]).consumed
        if !stopping { rustWheelMoves = rolls }
        if stopping || !rolls { wheelRoll = nil }
        return rolls
    }

    func cancelRustScroll() {
        let pages = holdsPagerChain
        if drawsRustPage || pages { _ = inputRustPage(at: .zero, events: [[.int(27)]]) }
        if pages { requestHostFrame(174) }
    }

    private var wheelIsPulled: Bool { hostedPage?.isPulled == true }

    private func dropRustSwipe() {
        guard drawsRustPage, let hostedPage, hostedPage.settle() else { return }
        _ = inputRustPage(at: .zero, events: [[.int(14)]])
        hostedPage.followSwipes()
        RenderWindows.current.redraw(51)
    }
    func pagePointer(_ event: [Value], _ p: CGPoint, _ modifiers: UInt32) -> UInt8? {
        let time = rustHoldsTab && !rustHoldsRow ? tabEventTime : clock.now
        guard let answer = runtime.pointer(event, window: p, flags: UInt(modifiers), time: time, threshold: dragThreshold) else { return nil }
        redraw(209)
        painter.dragged = answer.dragged.flatMap { runtime.projectedElement(instance: $0) }
        if let link = answer.link { open(link: link) }
        if let drag = answer.drag { offerDrag(drag) }
        if event.first == .int(0), answer.hold >= 0, longPress != nil {
            let ask = { [weak self] in
                guard let self else { return }
                let held = self.gestures.pressedPoint, shown = self.pointerPress?.checksWindowHit != true || self.painter.pressed.flatMap { self.windowPointerHit($0, at: held) } != nil
                self.hostedPointer([[.int(12), .double(held.x), .double(held.y), .bool(shown)]], at: held, modifiers: 0)
            }
            longPress = clock.schedule(answer.hold) { [weak self] in
                if self?.rustHoldsRow == true { self?.pendingRowPress = ask } else { ask() }
            }
        }
        return answer.flags
    }

    public let origin: AnyObject?
    let models: LoomModelAssetSource?
    let ownSounds: LoomAudioAssetSource?
    let probe: Probe?
    private(set) var openedSession: LoomLayoutSession?
    public var session: LoomLayoutSession { openedSession ?? open() }
    let scrollActions = ScrollActions()
    lazy var overlayEffects = OverlayEffects(screen: self)
    public let document: Document
    private var state: [String: Value]
    private let libraries: LoomLibraries
    private let opensRightToLeft: Bool
    public var rightToLeft: Bool { openedSession?.engine.rightToLeft ?? opensRightToLeft }
    public let trust: LoomTrust
    var maximumElements = LoomRuntimeLimits.elements
    var pageRules: String?
    public let clock: Clock
    var bell: (rang: Bool, fire: () -> Void)?, isRinging = false
    public let environment: Environment
    public let type: Typesetter
    public let images: Images
    public let painter: Painter
    var glassPull: LoomGlassPull?
    var theme: Palette { didSet { themeIdentity = theme.identity } }
    public private(set) lazy var themeIdentity = theme.identity
    public var keepsTheme = false
    private var chosenTheme: (() throws -> Palette)?
    private var tokenState: Value?
    private lazy var openingMeta = document.openingMeta(state: state, environment: environment)
    private let shade: String?
    public internal(set) var background = Ink.clear
    var updates: [String: Value]
    private var previousLayers: Value?
    public private(set) var size: CGSize
    var pointer: CGPoint?, drawnPointer: PointerLook?, drawnDue: Double?
    private var cursorChecks = CursorChecks()
    var shownCursor: UInt32??
    private var heldCursor: UInt32??
    var awaitsFrame = false
    private weak var pressedSpoiler: Element?
    var carried = LoomDropContents(kinds: DropKinds.files)
    private(set) var pointerPress: LoomPointerPress?
    private var buttonPressCancelled = false
    private var pinches: [LoomEventKind: PinchRoute] = [:]
    var hostPinch: ((LoomEventKind, CGPoint, Double, Pinch) -> Void)?
    public var menuPoint = CGPoint.zero
    public static var isWindowActive: () -> Bool = { RenderWindows.current.isActive }
    public static var speller: LoomSpellingChecker?
    var wasActive = false
    package var gestures = LoomGestureState()
    private var passed = false
    private var hoveredRows = 0
    var drawnPlaces: (Int, Int, Int?, Bool) = (0, 0, 0, false)
    var stirred = false
    private var selectingText = false, selectionGrew = false, clearing = false
    private var traced = ""
    private var longPress: (() -> Void)?
    private var pendingRowPress: (() -> Void)?
    private var releasedRow = false
    let tooltips: Tooltips
    var hostTooltip: (CGPoint) -> AnyObject? = { _ in nil }
    var scrollRouter = ScrollRouter()
    var glideOwner: GlideOwner?
    var scrollModifiers: UInt32 = 0
    var passesThroughNonInteractive = false
    var isReached: ((CGPoint) -> Bool)?
    var routesKeys = true, routesShortcutKeys = true
    var isAccessibilityHidden = false
    var viewSpeech: (() -> (role: LoomAccessibilityRole?, label: String?))?
    var isShielded = false, pageGuarded = false, mediaPlayed = false
    var isSecret = false { didSet { if isSecret != oldValue { askAgain() } } }
    public var dragThreshold = LoomPressTravel.dragThreshold
    var accessHost: () -> (isOutside: Bool, screen: Screen?) = { (false, nil) }
    var isWithheld: (_ readsSensitive: Bool) -> Bool = { _ in false }
    var accessHitTest: () -> ((CGPoint) -> Bool)? = { nil }
    var isOutsideAccess: Bool { isAccessibilityHidden || accessHost().isOutside }
    public var inputCaptureHint: String?
    public var textFieldInset: CGFloat { get { type.textFieldInset } set { type.textFieldInset = newValue } }
    var captureHintStart: Double?
    weak var host: AnyObject?
    public var loomCallOrigin: AnyObject { host ?? self }
    var hostedTexts: [String: HostedText] = [:]
    static let hostedTextLimit = 512
    var hostFocus: ((Element?) -> Void)?
    var hostActivation: ((Element) -> Void)?
    var maySelect: (() -> Bool)?
    weak var textHost: ScreenTextHost?
    var offersSelected = true
    public var pointerCursor: ((CGPoint) -> String?)?
    var selectionRules = LoomSurfaceTextRules()
    var hostMeasure: LoomNativeControlMeasure?
    var pinchPaths: [LoomEventKind: [PinchedView]] = [:]
    var claimedSwipe: ((LoomInputEvent) -> Void)?
    var publishedSize: CGSize?
    var cancelScrollEnd: (() -> Void)?
    var windowScroll: (() -> Void)?
    var liveScrollRests = false
    var glideStarted: (Element) -> Void = { _ in }
    var hostWheel: ((CGPoint, HostWheel) -> Bool)?
    var claimedWheel: ((CGPoint, HostWheel) -> Void)?
    var hostTakesWheel: ((CGPoint, HostWheel) -> Bool)?
    var refusesWheel: ((CGPoint, HostWheel) -> Bool)?
    var declinesWheel: ((CGPoint, HostWheel) -> Bool)?
    var holdingScreen: (() -> Screen?)?
    lazy var scrollPathPage: () -> Screen? = { [weak self] in self }
    public var scrollingByTouch = false
    var wheelPath = WheelPath()
    var movesUnderPointer = false { didSet { if movesUnderPointer, !drawing { asksForFrame() } } }
    var asksForFrame: () -> Void = { requestHostFrame(210) }
    var userScrolled: () -> Void = {}
    var holdsPagerChain: Bool { hostedPage?.holdsPagerChain == true }
    static weak var touchedScroll: Element?
    public weak var documentLiveScroll: Element?
    var liveScrollIsGesture = false
    public var documentLiveScrollOffset: CGFloat = 0
    var cancelLiveEnd: () -> Void = {}
    private var swipePress = false
    private var pendingFieldText: [String: String] = [:]
    var holdsOldSecrets = false
    private var shown = false
    private(set) var drawing = false
    private(set) weak var frameRoot: Screen?
    public private(set) var frameNumber: UInt64 = 0
    private(set) var scale = 1.0
    let themeListeners = LoomThemeListeners()
    struct Described: Hashable { let id: UInt64, part: UInt32 }
    var described: [Described: Access.Node] = [:]
    var slotRows: [String: [Described: Access.Node]] = [:]
    var hostedOwners = HostedOwners()
    let loadMore = LoomLoadMoreTracker()
    private var unrevealed: Element?
    private(set) weak var hostFocusTarget: Element? { didSet { if let hostFocusTarget { hostFocus?(hostFocusTarget) } } }
    private weak var spoken: Element?
    public func speak(_ element: Element?) { spoken = element }
    var wantedFocus: (id: String, selectAll: Bool)?
    var wantedShakes: [(id: String, whole: Bool, silent: Bool)] = []
    var leavesRust = false
    public var nested: [String: Screen] = [:]
    private var nestedBefore: [String: Screen] = [:]
    public private(set) var flights: Flights?
    public weak var parent: Screen?
    private(set) weak var hostElement: Element?
    private enum InputOrigin { case layout(CGPoint), pinned(UInt64, CGPoint, revision: Int) }
    private var inputOrigin = InputOrigin.layout(.zero)
    var lastInputPath: [Screen]?
    var hoveredChild: Screen?
    var hoveredHolders: [Screen] = []
    var childPointer = CGPoint.zero
    weak var pressedChild: Screen? {
        didSet {
            guard oldValue !== pressedChild, !runtime.lazyForEaches.isEmpty, let page = runtime.handle else { return }
            var paths: [ObjectIdentifier: [Value]] = [:]
            _ = page.observe([.string("keepPressedHost"), pressedChild?.hostElement.flatMap { self.runtime.pagePath(to: $0, &paths) }.map(Value.list) ?? .null])
        }
    }
    private weak var secondaryChild: Screen?
    weak var draggedChild: Screen?
    var dropInput: ((CGPoint?, String?) -> Bool)?
    public private(set) var placement = Affine()
    var slid = CGPoint.zero
    public var keyScreen: (() -> Screen?)?
    public var hasKeyboard = { true }
    public var paintsBackground = true
    var startsSourcesOnOpen = true
    private let children = ChildScreens()
    private weak var sizedBy: Screen?
    private var isOpen = false
    var holdsViews = false
    var raised: [String: RaisedLayer] = [:], lifted: [String: Screen] = [:], inLayers: [String: Screen] = [:]
    var beganNumber: UInt64?
    public var embedded: ((String) -> Screen?)? {
        didSet {
            type.measureChild = embedded == nil ? nil : { [weak self] in self?.measureChild($0, offered: $1) }
            guard isOpen else { return }
            invalidateLayout()
            requestHostFrame(211)
        }
    }
    public var emitted: ((String, [Value]) -> Bool)?
    var needsFlush: (() -> Void)?
    var rowsChanged: (() -> Void)?
    var spoilersChanged: (() -> Void)?
    var handsOverFocus: ((Screen, Bool) -> Bool)?
    var typed: ((String, String, Int) -> Void)?
    var pressed: ((String, String, Range<Int>) -> Bool)?
    var submitted: ((String, String) -> Void)?
    private(set) lazy var scenes = document.uses(.scene3d) ? Scenes(self) : nil
    var wordLayers: [String: (dust: LoomDustLayer?, blink: (UInt32, Range<Double>)?)] = [:]
    private var holdsSecretInput: Bool { !secretInputs.isEmpty || painter.texts.holdsSecret || rustFieldElement?.style.secretField.isEmpty == false }
    private var permitsRustDisplay: Bool { !painter.leavesOutProtected && (!GlassHost.capturing || permitsCapture) }
    private var permitsPresentation: Bool { !painter.leavesOutProtected && permitsCapture }
    var permitsCapture: Bool { !isSecret && !isShielded && !isHeldFromCapture() && !holdsSecretInput && type.secrets.isEmpty && !holdsOldSecrets }
    private var secretInputs: [String: DesktopSecretInput] = [:] { didSet { if secretInputs.isEmpty != oldValue.isEmpty { askAgain() } } }
    private var refreshingInputs = false
    var arranged: ((CGSize, Double, Double) -> Void)?
    public var offered: (([UInt8]) -> (flags: UInt8, cursor: String?))?
    public var located: (([UInt8]) -> [UInt8]?)?
    private(set) var isLed = false, toldPage: UInt64?, pageLeftInput = false
    public var keyTurn: UInt8 = 0
    private var isAnswering = false
    public var title: String
    public let initialSize: CGSize

    public var runtime: LoomRustSession { session.runtime }

    public init(_ parts: Parts) {
        let images = parts.images, document = parts.document
        (self.document, title, state, updates, libraries) = (document, parts.title, parts.state, parts.updates, parts.libraries)
        (size, initialSize, opensRightToLeft, trust) = (parts.size, parts.size, parts.rightToLeft, parts.trust)
        (origin, probe) = (parts.origin, parts.probe)
        (models, ownSounds) = (parts.models, parts.sounds)
        (theme, chosenTheme, self.images, environment, clock) = (parts.theme, parts.chosenTheme, images, parts.environment, parts.clock)
        shade = parts.background ?? document.meta["background"]?.asString
        (tooltips, type) = (Tooltips(clock), Typesetter(palette: theme, images: images))
        if probe?.keepsSizeSlots == true { publishedSize = size }
        painter = Painter(type: type, images: images, document: document)
        environment.type = type
        environment.symbols = { images.drawsSymbol($0) }
        (painter.nativeControls, painter.isFixture) = (parts.nativeControls, parts.isFixture)
        dress(nil)
    }

    public convenience init(document: Document, title: String, size: CGSize, state: [String: Value], rightToLeft: Bool = false, palette: Palette? = nil, images: Images? = nil, libraries: LoomLibraries = .standard, trust: LoomTrust = .app, fallback: LoomEnvironment? = nil) throws {
        let clock = Clock(), environment = Environment()
        environment.fallback = fallback
        var parts = Parts(document: document, title: title, size: size, theme: try palette ?? Palette(file: nil, name: "Day"), images: try images ?? Images(icons: nil, media: nil),
                          environment: environment, libraries: clock.install(in: libraries, for: document), clock: clock)
        (parts.trust, parts.state, parts.rightToLeft) = (trust, state, rightToLeft)
        self.init(parts)
    }

    public func change(_ animation: Double, _ body: (LoomRustSession) -> Void) {
        if animation > 0 { runtime.animateNextFlush(animation) }
        body(runtime)
    }

    public func followSystemTheme() {
        guard let palette = try? chosenTheme?(), palette.isDark != theme.isDark else { return }
        wear(palette)
        requestHostFrame(212)
    }

    func wear(_ palette: Palette) {
        let keepsLayout = !isOpen || palette.hasFonts(of: theme)
        theme = palette
        dress(tokenState)
        if !keepsLayout { runtime.invalidateAllLayout() }
    }

    private func follow(scale: Double) {
        guard scale != self.scale else { return }
        self.scale = scale
        themeListeners.notify()
    }

    private func invalidateLayout() {
        runtime.invalidateAllLayout()
        let parent = sizedBy
        sizedBy = nil
        parent?.invalidateLayout()
    }

    private func prepare(_ child: Screen, for e: Element) {
        if !child.keepsTheme, LoomChildDocumentPolicy.shouldApplyTheme(previous: child.themeIdentity, next: themeIdentity) { child.wear(theme) }
        children.write(e, to: child)
    }

    private func measureChild(_ e: Element, offered: CGSize) -> CGSize? {
        guard !ChildScreens.takesOffer(e, offered), let child = embedded?(Painter.source(e)) else { return nil }
        prepare(child, for: e)
        child.sizedBy = self
        child.follow(scale: scale)
        child.session.engine.scale = CGFloat(scale)
        child.session.engine.interfaceScale = session.engine.interfaceScale
        let result = child.session.size(maxWidth: offered.width)
        child.syncInputs()
        return result
    }

    private func dressByState() -> Bool {
        let tokens = document.meta["tokensState"]?.asString.flatMap { runtime.value(of: $0) }
        guard tokens != tokenState else { return false }
        dress(tokens)
        return true
    }

    private func dress(_ state: Value?) {
        tokenState = state
        var palette = theme
        palette.apply(tokens: [document.meta["tokens"], state])
        type.palette = palette
        background = shade == "clear" ? palette.ink(.token("background"), "background") : palette.ink(shade.flatMap { ColorRef(string: $0) }, "background")
        themeListeners.notify()
    }

    func installed(in libraries: LoomLibraries) -> LoomLibraries {
        var installed = libraries
        if OverlayEffects.uses(document) { installed = overlayEffects.install(in: installed, for: document) }
        if let scenes { installed = scenes.install(in: installed) }
        return installed
    }

    private func open() -> LoomLayoutSession {
        let clock = clock, installed = installed(in: libraries)
        let state = rightToLeft ? state.merging(["env.rtl": .bool(true)]) { $1 } : state
        let made = LoomLayoutSession(document: document, state: SystemDisplay.settings.seeded(state, for: document), measurer: type, environment: environment,
                                     libraries: probe?.libraries(installed) ?? installed, trust: trust, maximumElements: maximumElements, visibleRowsOnly: true,
                                     windowClock: ({ clock.now }, { clock.media }, { clock.elapsed }), imageSizes: environment.imageSize, pageRules: pageRules)
        (made.engine.rightToLeft, made.hostRules.buildsRowsAheadLater) = (rightToLeft, probe == nil)
        made.engine.holdsHiddenPages = made.runtime.hasPagers && !made.runtime.hasGeometryBindings
        if let publishedSize { _ = made.runtime.handle?.observe([.string("keepViewSize"), .double(publishedSize.width), .double(publishedSize.height)]) }
        made.runtime.actionTimerClock = { [weak self] in self?.isLed == true ? {} : self?.timer($0, $1, $2) }
        made.runtime.submitsSecret = { [weak self] in self?.submitSecret($0, $1) }
        made.runtime.answersWindow = { [weak self] in self?.answerWindow($0) }
        probe?.prepare(made.runtime)
        made.runtime.delegate = self
        made.flushed = { [weak self, weak made] _, _ in
            if let self, let made, self.type.spoilers.cover(outside: made.runtime.root) { self.spoilersChanged?() }
        }
        SystemDisplay.adopt(made.runtime, given: state)
        if document.meta["requires"] == nil, !document.handlers.contains(where: { $0.name == Document.openingMetaHandler }) {
            self.state = [:]
        }
        painter.follow(made)
        openedSession = made
        if startsSourcesOnOpen { made.runtime.activateSources() }
        isOpen = true
        return made
    }

    public func loomRuntime(_ runtime: LoomRustSession, emitted name: String, args: [Value]) {
        if let emitted, emitted(name, args) { return }
        Log.note("event \(name)(\(args.map(\.text).joined(separator: ", ")))")
    }

    public func loomRuntimeNeedsFlush(_ runtime: LoomRustSession) {
        if isRinging, !runtime.awaitsFlush { return }
        if let needsFlush { needsFlush() } else if updates.isEmpty { redraw(52) }
    }

    public func loomFrames(maxFps: Double, _ tick: @escaping (Double) -> Void) -> () -> Void {
        redraw(53)
        let id = clock.frames.add(maxFps: maxFps, initialTimestamp: drawing ? clock.advanced : nil, tick: tick)
        return { [weak clock] in clock?.frames.remove(id) }
    }

    public func loomRuntimeWillScheduleActions(_ runtime: LoomRustSession) { LeftTimers.follow(self) }

    public func frame(_ size: CGSize, scale: Double, time: Double, on canvas: Canvas = .empty) {
        placement = Affine()
        frame(size, scale: scale, time: time, on: canvas, visible: .everywhere, rootScreen: self, number: frameNumber &+ 1)
    }

    private var presentsMedia = false
    private lazy var hasFireTimer = document.has(.fireTimer)
    private func supplyTimerWall(_ roots: [Value] = []) {
        runtime.dirty = true
        _ = runtime.handle?.observe([.string("timerWall"), .double(painter.wall())] + roots)
    }
    private func supplyPresentedWall(_ child: Screen) {
        let roots = raised.values.compactMap { $0.screen === child ? $0.presented?.element : nil }
        child.presentsMedia = child.document.has(.media)
        if child.hasFireTimer || child.presentsMedia { child.supplyTimerWall([.list(child.hostedPage?.handles(roots).map { .int($0.id) } ?? [])]) }
    }
    private func beginFrame(_ size: CGSize, scale: Double, time: Double, rootScreen: Screen, number: UInt64) {
        let resumingFrames = frameRoot !== rootScreen || number &- frameNumber > 1
        (frameRoot, frameNumber) = (rootScreen, number)
        arranged?(size, scale, time)
        (self.size, shown) = (size, true)
        follow(scale: scale)
        drawing = true
        if resumingFrames { runtime.pauseFrames(for: time - clock.advanced) }
        clock.advance(to: time, resumingFrames: resumingFrames, with: rootScreen.clock, holdsTimers: clockHoldsTimers)
        if bell != nil, !keepsTimers { advanceTimers(to: clock.elapsed) }
        if hasFireTimer || presentsMedia { supplyTimerWall(); presentsMedia = false }
        type.spoilers.time = time
        if rootScreen === self { flights?.step(at: time, in: self) }
        followFlights(of: rootScreen)
        if holdsOldSecrets || type.needsSweep { type.sweep() }
        if holdsSecretInput || !pendingFieldText.isEmpty || holdsOldSecrets {
            takeUpdates(in: size)
            relayout()
        }
        if !type.secrets.isEmpty && !permitsRustDisplay {
            if hostedPage == nil { _ = updateHostedPage(size, scale: scale, time: time) }
            bindPrivateText(time)
        }
    }

    func frame(_ size: CGSize, scale: Double, time: Double, on canvas: Canvas, visible: Area, rootScreen: Screen, number: UInt64) {
        beginFrame(size, scale: scale, time: time, rootScreen: rootScreen, number: number)
        defer { drawing = false }
        if parent == nil { GlassClock.frame(time) }
        painter.reducesMotion = reducesMotion
        guard drawRustPage(size, scale: scale, time: time, canvas: canvas) else { return }
        finishRustPage(at: time)
    }

    var pinsLag: Bool { painter.rowPins?.lags == true || nested.values.contains(where: \.pinsLag) }

    var shownDocuments: [String: Screen] { nested.merging(nestedBefore) { now, _ in now } }
    var hosting: (parent: Screen, element: Element)? { parent.flatMap { parent in hostElement.map { (parent, $0) } } }

    public var showsMenu: Bool { painter.menu != nil || openMenu != nil }

    func isIn(_ window: LoomRenderWindow) -> Bool {
        shown && (window.screen === self || parent.map { parent in parent.isIn(window) && parent.shownDocuments.values.contains { $0 === self } } == true)
    }

    package var isInWindow: Bool { isIn(RenderWindows.current) || RenderWindows.all.contains { isIn($0) } }

    func isDrawn(with window: Screen) -> Bool { frameRoot === window && frameNumber == window.frameNumber }

    func openFlights() -> Flights {
        if let flights { return flights }
        let opened = Flights()
        take(opened)
        return opened
    }

    private func followFlights(of root: Screen) { painter.flights = root.flights.flatMap { $0.isIdle ? nil : $0 } }

    public func take(_ flights: Flights) {
        self.flights = flights
    }

    var isHeldFromCapture: () -> Bool = { false }
    var showsGuarded: Bool {
        !permitsCapture || pageGuarded || nested.values.contains(where: \.showsGuarded) || movesGuarded
    }
    var movesGuarded: Bool {
        painter.flights?.airborne(in: self).contains(where: { protects(around: $0, subtree: true) }) == true
            || raised.values.contains { layer in layer.presented.map { !$0.isForeground && layer.screen.protects(around: $0.element, subtree: true, upTo: self) } == true }
    }

    func updateLayers(_ next: Value, replacing previous: Value?) {
        guard next != previous else { return }
        if updates["views"] == nil { previousLayers = previous }
        updates["views"] = next
    }

    func layerPatches(_ next: Value) -> [LoomListOp]? {
        guard let before = previousLayers?.asList, let after = next.asList, before.count == after.count, LoomListOps.enabled else { return nil }
        var changes: [LoomListOp] = []
        for i in after.indices {
            guard case let .record(a) = before[i], case let .record(b) = after[i] else { return nil }
            if a.sameStorage(as: b) { continue }
            guard let key = a["id"], b["id"] == key else { return nil }
            if let op = LoomListMerge.diffUpdateOp(key: key, old: before[i], new: after[i], at: i) { changes.append(op) }
        }
        return changes
    }

    func takeUpdates(in size: CGSize? = nil) {
        for (name, value) in updates {
            if name == "views", let ops = layerPatches(value), ops.isEmpty || runtime.applyListOps(name, ops) { continue }
            runtime.set(name, value)
        }
        (updates, previousLayers) = ([:], nil)
        if let size, publishedSize != size { publishedSize = size; runtime.publishViewSize(size) }
    }

    public func measure(width: CGFloat, limit: CGFloat, inset: CGFloat, scale: Double, time: Double) -> (height: CGFloat, list: Element?) {
        session.engine.holdsHiddenPages = false
        let (_, list) = fitList(in: CGSize(width: width, height: limit), inset: inset, scale: scale, time: time)
        return (session.engine.measurePage(runtime, CGSize(width: width, height: .infinity)).height, list)
    }

    public func preparePage(scale: CGFloat) -> Bool {
        guard let view = hostingView else { return false }
        let window = RenderWindows.all.first { $0.stage?.window === view.window } ?? RenderWindows.current
        if !shown, let screen = window.screen { clock.advance(to: screen.clock.now, resumingFrames: true, joining: true) }
        return updateHostedPage(view.bounds.size, scale: scale, time: clock.now) == nil
    }

    private(set) weak var fittedList: Element?

    public func fitList(in room: CGSize, inset: CGFloat, scale: Double, time: Double) -> (root: Element, list: Element?) {
        if !shown {
            clock.advance(to: time, resumingFrames: true, joining: true)
            if bell != nil, !keepsTimers { advanceTimers(to: clock.elapsed) }
        }
        takeUpdates()
        keepElements()
        session.engine.scale = CGFloat(scale)
        session.engine.interfaceScale = RenderWindows.current.interfaceScale
        let viewport = CGSize(width: room.width, height: shown ? size.height : room.height)
        wakeHostedPage()
        let root = layout(in: viewport)
        let (list, changed) = session.insetTopLists(by: inset) { window($0).apply(.zero).y < 1 }
        fittedList = list
        return (changed && list != nil ? layout(in: viewport) : root, list)
    }

    private func keepElements() {
        gestures.press?.follow(in: runtime)
        session.keptElements = [hostRow, pressedChild?.hostElement, focused, painter.selection?.element, gestures.magnifyTarget, gestures.rotateTarget, painter.pressed, painter.dragged, gestures.press?.element, painter.bar.held].compactMap { $0 }
            + painter.swipes.elements
    }

    private func hosts(_ child: Screen) -> Bool {
        child.hostElement.map { fieldIsVisible($0) && embedded?(Painter.source($0)) === child } == true
    }

    public func isBusy(_ e: Element) -> Bool { runtime.hasBusy && e.isInBusySubtree || hosting.map { $0.parent.isBusy($0.element) } == true }

    func wakeForHit() {
        guard !drawing else { return }
        if drawsRustPage, hostedPage?.holdsLists == true || runtime.hasDeferredRust || runtime.root.frame.isEmpty { wakeHostedPage() }
        finishOpening()
    }

    public func hit(_ p: CGPoint, _ match: (Element) -> Bool) -> (element: Element, local: CGPoint)? {
        wakeForHit()
        guard let found = uncoveredHit(p, { e, _ in match(e) }), !isBusy(found.element) else { return nil }
        return found
    }

    private func uncoveredHit(_ p: CGPoint, _ match: (Element, CGPoint) -> Bool) -> (element: Element, local: CGPoint)? {
        hitTargets(p, query: "hitUncovered", match)
    }

    private func pressTarget(_ p: CGPoint, _ match: (Element) -> Bool) -> (element: Element, local: CGPoint)? {
        guard let found = uncoveredHit(p, { match($0) && ($0.kind != .codeField || Self.codeCell(of: $0, at: $1) != nil) }), !isBusy(found.element) else { return nil }
        return found
    }

    private func hostTargets(_ p: CGPoint, handler: UInt64? = nil, captured: [Value] = [], capturedOnly: Bool = false) -> (bar: UInt64, planes: UInt64, children: LoomRustReader)? {
        if !drawing && !drawsRustPage { finishOpening() }
        var query: [Value] = [.string("hostTargets"), .double(p.x), .double(p.y), handler.map { .int(Int(truncatingIfNeeded: $0)) } ?? .null, .list(capturedOnly ? [] : missedLayers(p))]
        if !captured.isEmpty { query += [.list(captured), .bool(capturedOnly)] }
        guard var hits = runtime.request(query, observing: true),
              let bar = hits.integer(8), let planes = hits.integer(4) else { return nil }
        return (bar, planes, hits)
    }

    func barHits(at p: CGPoint) -> Element? {
        guard painter.bar.canShow, let id = hostTargets(p)?.bar, id != .max, hosting.map({ $0.parent.isBusy($0.element) }) != true else { return nil }
        return runtime.projectedElement(instance: id)
    }

    private func hitTargets(_ p: CGPoint, query: String = "hitTargets", _ match: (Element, CGPoint) -> Bool) -> (element: Element, local: CGPoint)? {
        if !drawing { finishOpening() }
        guard var hits = runtime.request([.string(query), .double(p.x), .double(p.y)], observing: true) else { return nil }
        while let id = hits.integer(8), let node = hits.count(), let x = hits.double(), let y = hits.double() {
            guard let element = runtime.projectedElement(instance: id), element.node == Int32(truncatingIfNeeded: node) else { continue }
            let local = CGPoint(x: x, y: y)
            if element.kind == .media, !hostInHitShape(element, local) { continue }
            if painter.rowPins?.awaitingPlacement == true, Self.chain(element).contains(where: { $0.style.hasRowPin }) { continue }
            if match(element, local) { return (element, local) }
        }
        return nil
    }

    public static func interactive(_ e: Element) -> Bool {
        if Field.takes(e) { return Field.opens(e) }
        return e.kind == .colorPicker || e.kind == .timePicker || e.isInteractive
    }

    public static let repeatedText: UInt32 = 9

    static func pointerModifiers(_ mask: UInt32) -> LoomModifierFlags {
        ([(1, .shift), (8, .command), (4, .option), (2, .control)] as [(UInt32, LoomModifierFlags)]).reduce([]) { mask & $1.0 != 0 ? $0.union($1.1) : $0 }
    }

    static func modifiers(_ mask: UInt32) -> Value { pointerModifiers(mask).names }

    static func flags(_ mask: UInt32) -> LoomModifierFlags {
        pointerModifiers(mask & (mask & 24 == 16 ? 5 : 7) | (mask & 16) >> 1)
    }

    static func mask(_ flags: LoomModifierFlags) -> UInt32 {
        let command: UInt32 = LoomSystem.current == .mac || flags.contains(.control) ? 24 : 18
        return ([(.shift, 1), (.control, 2), (.option, 4), (.command, command)] as [(LoomModifierFlags, UInt32)]).reduce(0) { flags.contains($1.0) ? $0 | $1.1 : $0 }
    }

    public static func draggable(_ e: Element) -> Bool { e.style.onDrag != nil && !e.style.disabled }

    private static func enabledText(_ e: Element) -> Bool { e.kind == .text && !e.style.disabled }

    private static let textKeepsPress = true

    private static func takesPressFirst(_ e: Element) -> Bool {
        [.colorPicker, .timePicker, .codeField, .keyEntry, .tokenField, .searchField].contains(e.kind)
    }

    private static func outranksText(_ e: Element) -> Bool { takesPressFirst(e) || e.kind == .textField && !e.style.disabled }

    private func takesText(_ e: Element) -> Bool {
        Self.enabledText(e) || !e.style.id.isEmpty && e.style.id == document.meta["textInteractionOccluder"]?.asString
    }

    func link(at p: CGPoint) -> (Element, String)? {
        pointed(at: p).flatMap { found in found.text.link.map { (found.element, $0.target) } }
    }

    private func pointed(at p: CGPoint) -> (element: Element, text: PointedText)? {
        guard let (e, local) = hit(p, takesText), e.kind == .text, let text = hostedPage?.text(e, at: local) else { return nil }
        return (e, text)
    }

    private func uncover(_ e: Element) {
        type.spoilers.time = clock.now
        type.spoilers.reveal(e)
        spoilersChanged?()
        if let hosted = type.hosted(e) {
            for (id, text) in hostedTexts where text === hosted {
                hostedTexts[id] = hosted.uncovered(at: type.spoilers.time)
                hostedPage?.remove(id, through: hosted.generation)
            }
            return
        }
        var p: Element? = e
        while let x = p {
            if let action = x.style.onTextAction {
                return runtime.perform(action: action, on: x, arguments: [.string("reveal"), .string("spoiler"), .null, .double(0), .double(0),
                                                                          .double(Double(e.frame.width)), .double(Double(e.frame.height))])
            }
            p = x.parent
        }
    }

    func open(link: String) { RenderWindows.current.open(link: link) }

    private func finishPointer(at time: Double, places: (Int, Int, Int?, Bool), drawsAgainSoon: Bool) {
        if places != drawnPlaces || places.3 {
            if places.3 || drawnPlaces.2 != nil || (places.0, places.1) != (drawnPlaces.0, drawnPlaces.1) { frameRoot?.stirred = true }
        }
        if places.1 != drawnPlaces.1 && document.hasScrollPaths { movesUnderPointer = true }
        drawnPlaces = places
        (drawnPointer, drawnDue, awaitsFrame) = (pointerLook, clock.next, false)
        if let slot = pressedChild?.hostElement, isBusy(slot) { settlePress(endsScrub: false) }
        if let child = pressedChild, !nested.values.contains(where: { $0 === child }) {
            if hosts(child) { child.cancelReorder(); child.releaseBar() }
            else { settlePress(endsScrub: false) }
        }
        for child in nestedBefore.values where !nested.values.contains(where: { $0 === child }) { child.cancelScroll(); child.releaseKeys() }
        nestedBefore = [:]
        let rowsChanged = hoveredRows != session.rowGeneration, gone = screensToExit.filter { !isNested($0) }
        hoveredRows = session.rowGeneration
        if !gone.isEmpty {
            forget(gone)
            gone.forEach { $0.exit() }
            hoverAfterScroll(childPointer)
        } else if let pointer, rowsChanged { hoverAfterScroll(pointer) }
        let looksAgain = movesUnderPointer && pressedChild == nil
        if looksAgain { movesUnderPointer = false }
        let followersMoved = painter.scrollPaths?.moved == true || nested.values.contains { $0.painter.rowPins?.moved == true || $0.painter.scrollPaths?.moved == true }
        if looksAgain || followersMoved, let p = hoveredChild == nil ? pointer : childPointer { hoverAfterScroll(p) }
        if pinches.values.contains(where: { route in route.child.map { child in !nested.values.contains { $0 === child } } == true }) { cancelPinch() }
        if let p = hoveredChild == nil ? pointer ?? tooltips.pointer : childPointer {
            if cursorChecks.isDue(at: p, time: time, drawsAgainSoon: drawsAgainSoon) {
                if stirred, pressedChild == nil, restsUnderPointer, !top.showsMenu, !isUnderMenu, !usesWheelFrames { lookAgain(at: p) }
            }
        }
        if parent == nil, pointer != nil || hoveredChild != nil { RenderWindows.current.show(cursor: pointerCursorKind) }
    }

    private var pointerLook: PointerLook { PointerLook(painter, at: pointer, tooltip: tooltips.current()) }

    var pointerChangesPicture: Bool {
        pointerLook != drawnPointer || (clock.next ?? .infinity) < (drawnDue ?? .infinity)
    }

    private func hostedHover(_ p: CGPoint, content: Bool, modifiers: UInt32) {
        guard hearsPointer || painter.pressed != nil else { return }
        hostedPointer([[.int(2), .double(p.x), .double(p.y), .null, .bool(content)]], at: p, modifiers: modifiers)
        followCursor(p)
    }

    func hover(_ point: CGPoint?, leavingAt: CGPoint? = nil, cause: LoomHoverHandler.Cause? = .content, redraws: Bool = true, relights: Bool = true) {
        // Text held by the pointer lights up nothing that comes under it.
        let relights = relights && rustDragWindow == nil
        if drawsRustPage, let cause, !painter.bar.isFrozen {
            if let p = point, cause == .move || runtime.hoverHandlers || document.uses(.onScrub, .onTextAction) {
                hostedHover(p, content: cause == .content, modifiers: scrollModifiers)
            } else if point == nil {
                let exit: [Value] = leavingAt.map { [.double($0.x), .double($0.y)] } ?? []
                hostedPointer([[.int(2)], [.int(2), .null] + exit], at: .zero, modifiers: 0)
            }
        }
        if let point, !hearsPointer, painter.pressed == nil {
            aimTooltip(at: point, PageLook(self, at: point), isActive: RenderWindows.isActive)
            if pointerChangesPicture { requestHostFrame(176) }
            return
        }
        if point == nil { shownCursor = nil }
        var acted = redraws
        pointer = point
        let p = showBar(point.flatMap { barHits(at: $0) }) ? nil : point, look = p.flatMap { PageLook(self, at: $0) }
        aimTooltip(at: p, look)
        if relights { (painter.hoverColored, painter.hoverContent) = (look?.color, look?.content) }
        if cause != nil {
            if scenes?.hover(p) == true { acted = true }
        }
        if !awaitsFrame { awaitsFrame = acted || pointerChangesPicture }
        if awaitsFrame { RenderWindows.current.redraw(55) }
    }

    public func child(_ p: CGPoint) -> Screen? { childTarget(p)?.screen }

    private func childTarget(_ p: CGPoint, handler: UInt64? = nil, under passed: [Screen] = [], capturedOnly: Bool = false) -> (screen: Screen, wheel: Bool)? {
        guard !nested.isEmpty, capturedOnly || hosting.map({ $0.parent.isBusy($0.element) }) != true else { return nil }
        var captured: [Value] = []
        if capturedOnly || handler != nil, let pins = painter.rowPins, wheelPath.taker != nil {
            for child in wheelPath.screens {
                if case let .pinned(id, _, revision) = child.inputOrigin, revision != pins.motionRevision, isNested(child) {
                    captured.append(.int(Int(truncatingIfNeeded: id)))
                }
            }
        }
        guard !capturedOnly || !captured.isEmpty,
              let targets = hostTargets(p, handler: handler, captured: captured, capturedOnly: capturedOnly),
              !painter.bar.canShow || targets.bar == .max else { return nil }
        var hits = targets.children
        while let id = hits.integer(8), let flags = hits.byte() {
            let element = runtime.projectedElement(instance: id)
            if flags & 8 != 0 {
                guard let x = hits.double(), let y = hits.double() else { return nil }
                if let e = element, let child = nested[Painter.source(e)], child.hostElement === e {
                    let inner = Painter.inner(CGRect(origin: .zero, size: e.frame.size), e.style.padding)
                    let hit = child.placement.apply(CGPoint(x: x - inner.minX, y: y - inner.minY))
                    if let at = placement.inverse?.apply(hit) {
                        child.inputOrigin = .pinned(id, CGPoint(x: at.x - p.x, y: at.y - p.y), revision: painter.rowPins?.motionRevision ?? 0)
                    }
                }
            }
            guard flags & 16 == 0, let e = element else { continue }
            let takes = screen(in: e, takes: p, under: passed)
            if !takes, flags & 2 == 0 { continue }
            let source = Painter.source(e)
            guard flags & 4 == 0, let child = nested[source] ?? raised[source]?.screen ?? lifted[source],
                  takes || !(child.passesThroughNonInteractive || child.ignoresPointer) || nested[source] !== child else { return nil }
            return (child, flags & 1 != 0)
        }
        return nil
    }

    public func isBackground(at p: CGPoint) -> Bool {
        if let child = child(p) { return child.isBackground(at: child.local(p)) }
        return top.painter.menu == nil && barHits(at: p) == nil
            && hit(p) { Self.interactive($0) || Self.draggable($0) || $0.scrollsContent || Field.takes($0) } == nil
    }

    private func pagePart(_ plane: RaisedPlane?) -> UInt32? {
        guard let plane else { return 1 }
        if plane == .view { return document.uses(.aboveNatives) ? 2 : nil }
        return raisedScrolls.firstIndex { $0 == plane.host }.map { UInt32($0 + 3) }
    }

    private func takesPointer(_ p: CGPoint, part: UInt32) -> Bool {
        hosting.map { $0.parent.isBusy($0.element) } != true && (hostTargets(p)?.planes ?? 0) & (1 << part) != 0
    }

    private func screen(in e: Element, takes p: CGPoint, under passed: [Screen] = []) -> Bool {
        guard e.kind == .media else { return false }
        let source = Painter.source(e), layer = raised[source]
        guard let child = layer?.screen ?? lifted[source] ?? nested[source], !passed.contains(where: { $0 === child }) else { return false }
        if let presented = layer?.presented { return presented.isForeground && presented.takes(p) }
        let local = child.local(p), takes: Bool
        if case let .scroll(scroll)? = layer?.plane { takes = child.hostTakesRaised(local, over: scroll) }
        else if layer != nil || lifted[source] != nil { takes = child.pagePart(layer?.plane).map { child.takesPointer(local, part: $0) } == true }
        else { takes = !child.ignoresPointer && (!child.passesThroughNonInteractive || child.takesPointer(local, part: 0) || child.child(local) != nil) }
        return takes && (child.isReached?(local) != false || passed.last.map(holders)?.contains { $0 === child } == true)
    }

    public func local(_ p: CGPoint) -> CGPoint {
        var point = p
        if let parent, let hostElement {
            switch inputOrigin {
            case let .pinned(_, delta, _):
                point = CGPoint(x: p.x + delta.x, y: p.y + delta.y)
            case let .layout(at):
                let origin = parent.window(hostElement).apply(.zero)
                point = CGPoint(x: p.x + (at.x - origin.x), y: p.y + (at.y - origin.y))
            }
        }
        return beforePress(placement.inverse?.apply(parent?.placement.apply(point) ?? point) ?? p)
    }

    private func primaryChild(at p: CGPoint) -> Screen? {
        guard let child = child(p) else { return nil }
        return painter.swipes.open != nil && hostedPage?.liesOnOpenRow(p) == true ? nil : child
    }

    private func preparePress(at p: CGPoint, button: UInt32) -> Bool {
        let target = button == 0 ? primaryChild(at: p) : child(p)
        if button == 0 { pressedChild = target } else { secondaryChild = target }
        if button == 0, barHits(at: p) != nil || hostKeepsFocus(at: p) { return true }
        let childKeepsFocus = target.map { $0.preparePress(at: $0.local(p), button: button) } ?? false
        if target == nil, !hostTakesFocus, (hit(p) { Field.takes($0) }?.element ?? inputNear(p)) == nil { return true }
        guard button == 0, runtime.declinesFocus, let (e, _) = hit(p, { e in
            e.style.declinesFocus || e.isPointerControl(isInteractive: Self.interactive)
                || self.screen(in: e, takes: p)
        }) else { return childKeepsFocus }
        return e.style.declinesFocus || (e.kind == .media && childKeepsFocus && nested[Painter.source(e)] === target)
    }

    private func blur(keepingFocus: Bool = false, keepingSelection: Bool = false) {
        if !keepingSelection { painter.selection = nil }
        closeOwnMenu()
        if !keepingFocus { focus(nil) }
        for child in nested.values { child.blur(keepingFocus: keepingFocus) }
    }

    func closeSwipes(except child: Screen? = nil) -> Bool {
        nested.values.filter { $0 !== child }.reduce(closeSwipe()) { $1.closeSwipes() || $0 }
    }

    @discardableResult
    func closeSwipe() -> Bool {
        if painter.swipes.tracks { dropRustSwipe() }
        return painter.swipes.close()
    }

    public func strip(at p: CGPoint) -> Element? {
        hit(p) { $0.kind == .hscroll && !$0.isPager && $0.contentSize.width > $0.frame.width + 1 || scrollsTitles($0) }?.element
    }

    public static var reportsLift = true

    @discardableResult
    func scrollAction(at p: CGPoint, dx: Double, dy: Double, precise: Bool) -> Element? {
        guard runtime.scrollHandlers, let target = scrollHandler(at: p),
              turnRustPage(p, dx: dx, dy: dy, precise: precise, routed: true, heard: true) == true else { return nil }
        return target
    }

    public func lift(velocity: CGPoint = .zero) -> Bool {
        Self.touchedScroll = nil
        endScrollGesture(.ended)
        painter.swipes.endWheel()
        guard painter.swipes.tracks else { return liftScroll(velocity: velocity) }
        endRustWheel(8)
        painter.swipes.lift()
        scrollRouter.reset()
        return true
    }

    public func move(_ p: CGPoint, held: Bool, modifiers: UInt32 = 0) {
        if held { yieldToRow() } else { heldCursor = nil; releaseBar() }
        if gestures.scrollPoint != p {
            endWindowScroll(.ended)
            if cancelScrollEnd != nil, !painter.swipes.tracks { endScrollRoute(.ended) }
        }
        if hostedMove(p, held: held, modifiers: modifiers) { return }
        wakeHostedPage()
        let rests = !held && restsUnderPointer
        if wheelPath.taker != nil, wheelPath.last?.point != p { wheelPath = WheelPath() }
        if !held {
            cancelReorder()
            cancelTextDrag()
        }
        painter.bar.isFrozen = held
        if painter.bar.isPressed { return }
        if painter.menu != nil {
            pointer = p
            return tellEditMenu([.int(2), .double(Double(p.x)), .double(Double(p.y)), .null, .bool(false)])
        }
        if let child = held ? pressedChild : child(p) {
            enterChild(child, at: p)
            child.move(child.local(p), held: held, modifiers: modifiers)
            return held ? () : hoverAround(p)
        }
        exitChildren(at: p)
        if held, swipePress { return }
        if held { gestures.pressedPoint = p }
        if bodyPointer(held ? .drag : .up, p) { return requestHostFrame(215) }
        if !held { cancelGlass() }
        if held { dragRustEntry(p, modifiers: modifiers) }
        if held, selectingText, let e = painter.selection?.element, let local = inside(p, of: e),
           let selection = hostedPage?.select(e, at: local, TextSelection.drag, on: p)?.text {
            painter.selection = selection
            if !selection.isEmpty { painter.pressed = nil }
        }
        if held {
            pointerPress?.move(to: p, threshold: pressSlop)
            yieldToRow()
        }
        if !held {
            painter.pressed = nil
            pointerPress = nil
        } else if let e = painter.pressed {
            dragPress(e, to: p)
        }
        hover(p, cause: .move, redraws: !rests, relights: !held || painter.pressed != nil && painter.pressed?.kind != .stepSlider)
    }

    private var restsUnderPointer: Bool {
        heldCursor == nil && painter.pressed == nil && !rustHoldsRow && !painter.bar.isPressed
            && windowScroll == nil && cancelScrollEnd == nil
    }

    var highlighted: Element? { painter.hoverColored }

    private func yieldToRow() {
        if !buttonPressCancelled, isLiftingRow { clearRowPress() }
    }

    func clearRowPress() {
        cancelLongPress()
        cancelGlass()
        painter.pressed = nil
        buttonPressCancelled = true
    }

    @discardableResult
    func cancelTextDrag() -> Bool {
        var cancelled = false
        for child in nested.values where child.cancelTextDrag() { cancelled = true }
        if rustDragWindow != nil {
            if isRustTyping { rustKey("escape", modifiers: 0, window: nil) }
            rustDragWindow = nil
            return true
        }
        return cancelled
    }

    func cancelTabSelection() -> Bool {
        guard rustHoldsTab else { return false }
        hostedPointer([[.int(7)]], at: .zero, modifiers: 0)
        requestHostFrame(222)
        return true
    }

    @discardableResult
    func cancelReorder() -> Bool {
        var cancelled = false
        for child in nested.values where child.cancelReorder() { cancelled = true }
        if cancelTabSelection() { cancelled = true }
        guard rustHoldsRow, !releasedRow else { return cancelled }
        if !isLiftingRow { _ = hostedMove(gestures.pressedPoint, held: true, modifiers: 0) }
        let lifted = isLiftingRow
        hostedPointer([[.int(7)]], at: .zero, modifiers: 0)
        guard lifted, !rustHoldsRow else { return cancelled }
        if !buttonPressCancelled { clearRowPress() }
        requestHostFrame(223)
        return true
    }


    package var heldElement: Element? { painter.dragged ?? painter.pressed }

    public func releaseCursor() { heldCursor = nil }

    public func settlePress(endsScrub: Bool = true) {
        settlePress(at: nil, endsScrub: endsScrub)
    }

    func settlePress(at point: CGPoint?, endsScrub: Bool = true) {
        if let point {
            gestures.pressedPoint = point
            hostedPointer([[.int(1), .double(point.x), .double(point.y), .null, .bool(true), .bool(true)]], at: point, modifiers: 0)
        } else { hostedPointer([[.int(7), .bool(endsScrub)]], at: .zero, modifiers: 0) }
        releaseCursor()
        cancelLongPress()
        cancelTextDrag()
        cancelToggle()
        cancelGlass()
        cancelExternalGlassPresses()
        bodyPointer(.cancel, .zero)
        (painter.pressed, pointerPress) = (nil, nil)
        if swipePress { swipePress = false; wakeHostedPage() }
        buttonPressCancelled = true
        endGlide()
        releaseBar()
        pressedSpoiler = nil
        (selectingText, selectionGrew, clearing) = (false, false, false)
        cancelReorder()
        painter.leftPress = nil
        cancelPressedChild(endsScrub: endsScrub)
    }

    private func cancelPressedChild(endsScrub: Bool = true) {
        let child = pressedChild
        pressedChild = nil
        child?.settlePress(endsScrub: endsScrub)
    }

    func cancelLongPress() {
        longPress?()
        longPress = nil
        pendingRowPress = nil
    }

    public func down(_ p: CGPoint, button: UInt32, clicks: Int, modifiers: UInt32, keepingFocus: Bool? = nil) {
        if let input = DocumentWindowInput(button: button, modifiers: modifiers) { announce(input, at: p) }
        if drawsRustPage { painter.scrollPaths?.follow(self) }
        if button == 0, !showsMenu, primaryChild(at: p) == nil {
            if painter.swipes.tracks { dropRustSwipe() }
            tapOnPress { hostedPointer([[.int(0), .double(p.x), .double(p.y), .int(clicks)] + (modifiers & 4 != 0 ? [.bool(true)] : [])], at: p, modifiers: modifiers, keepsFocus: keepingFocus == true) }
        } else if button == 0, rustHoldsRow {
            cancelReorder()
            if !buttonPressCancelled { clearRowPress() }
        }
        if button == 0, rustHoldsTab { return dismissTooltips() }
        if button == 0, pressRustField(p, clicks: clicks, modifiers: modifiers, enabled: !swipePress && keepingFocus != true) { return focus(nil) }
        wakeHostedPage()
        cancelTextDrag()
        dismissTooltips()
        if painter.menu != nil {
            buttonPressCancelled = true
            return tellEditMenu([.int(0), .double(Double(p.x)), .double(Double(p.y)), .int(clicks)])
        }
        guard parent != nil || CGRect(origin: .zero, size: size).contains(p) else { return }
        if button != 0, isLiftingRow || painter.bar.isPressed || rustHoldsTab { return }
        cancelGlass()
        if button == 0 {
            heldCursor = pointer == p ? shownCursor : nil
            if heldCursor == nil {
                if painter.bar.shown != nil { heldCursor = .some(0) }
                else { followCursor(p, pressing: true) }
            }
        }
        menuPoint = p
        _ = hitTargets(p) { e, _ in
            if e.kind == .scroll { scrollActions.cancel(e, keyedOnly: true) }
            return false
        }
        if button == 0, pressBar(at: p) { return }
        if button == 0, swipePress { buttonPressCancelled = false; return }
        let keep = keepingFocus ?? preparePress(at: p, button: button)
        func resign(toText: Bool = false) {
            guard !keep else { return }
            focus(nil)
            if !toText { textHost?.takePointerFocus() }
        }
        func startPress(onText: Bool = false) { resign(toText: onText) }
        if button == 0 { _ = closeSwipes(except: pressedChild) }
        let target = button == 0 ? pressedChild : secondaryChild
        let around = button == 1 ? target.map(holders) ?? [] : []
        for other in nested.values where other !== target { other.blur(keepingFocus: keep, keepingSelection: around.contains { $0 === other }) }
        if let target {
            resign()
            painter.selection = nil
            enterChild(target, at: p)
            hoverAround(p)
            return target.down(target.local(p), button: button, clicks: clicks, modifiers: modifiers, keepingFocus: keep)
        }
        exitChildren(at: p)
        hover(p)
        if button == 1 { return pressSecondary(at: p) }
        if button == 2 { return pasteSelection(at: p) }
        guard button == 0 else { return }
        #if os(macOS)
        if modifiers & 2 != 0 { return pressSecondary(at: p) }
        #endif
        if startsLook(at: p, modifiers: modifiers) { return resign() }
        pointerPress = nil
        buttonPressCancelled = false
        clearing = false
        (selectingText, selectionGrew) = (false, false)
        (painter.pressed, painter.leftPress) = (nil, nil)
        gestures.pressedPoint = p
        if reachesBody(at: p), bodyPointer(.down, p) { return requestHostFrame(226) }
        let control = pressTarget(p, Self.takesPressFirst)
        if clicks > 1, document.meta["tableRowPointerActivation"]?.isTruthy == true, pressTarget(p, Self.outranksText) == nil { return }
        let under = control == nil ? pointed(at: p) : nil
        pressedSpoiler = under?.text.isConcealed == true ? under?.element : nil
        if pressedSpoiler != nil {
            painter.selection = nil
            return startPress()
        }
        let onLink = under?.text.link != nil || control == nil && textActionHit(at: p) != nil
        let selects = select(p, clicks: clicks, extending: modifiers & 1 != 0)
        if !keep { textHost?.pressed(onText: selectingText || selectionGrew, extending: modifiers & 1 != 0) }
        if selects { return startPress(onText: true) }
        guard let (e, local) = control ?? pressTarget(p, Self.interactive) else {
            if !keep, !selectingText, !onLink, let field = inputNear(p) {
                if !isRustTyping { focus(field) }
                return
            }
            startPress(onText: selectingText)
            return
        }
        if Field.takes(e), !Field.opens(e) { return }
        if Self.textKeepsPress, selectingText, painter.selection?.element !== e { return startPress(onText: true) }
        if e.kind == .colorPicker { return }
        if e.kind == .timePicker {
            guard !keep || rustFieldElement === e else { return }
            focus(nil)
            pressInput(e, p, clicks: clicks, modifiers: modifiers)
            return
        }
        painter.pressed = e
        clearing = clears(e, at: local)
        if clearing { return }
        if Field.takes(e) {
            // A press on a person is the page's own to answer: the field takes the keyboard only once the person is chosen.
            if e.kind == .tokenField, !e.style.disabled, let clears = hostedPage?.clearsToken(e, at: local) {
                if !keep || clears || rustFieldElement === e { _ = pressRustField(p, clicks: clicks, modifiers: modifiers) }
                return
            }
            guard !keep || rustFieldElement === e else { return }
            focus(nil)
            pressInput(e, p, clicks: clicks, modifiers: modifiers)
            return
        }
        startPress(onText: selectingText)
        if e.kind == .slider || e.kind == .stepSlider || e.kind == .chartPreview { return }
        pointerPress = LoomPointerPress(on: e, from: p, checksWindowHit: checksWindowPointer(e))
        if e.kind == .chartLegend { return }
        if LoomPointerPress.takesHold(e) {
            if !selectingText, !onLink {
                if painter.pressed === e { pressGlass(e, p) }
            }
        }
    }

    public var reducesMotion: Bool { probe.map { !$0.moves } ?? (runtime.value(of: "env.reduceMotion")?.isTruthy == true || LoomStandardLibrary.reduceMotion) }

    private var picksChart: Bool {
        guard drawsRustPage, let e = painter.pressed, !e.style.disabled, !buttonPressCancelled else { return false }
        return e.kind == .chartPreview || e.kind == .chartLegend || (e.kind == .pieChart || e.kind == .chart) && pointerPress?.isDrag != true
    }
    public func up(_ p: CGPoint, button: UInt32, clicks: Int, modifiers: UInt32) {
        defer { if button == 0 { swipePress = false } }
        let liftedRow = isLiftingRow
        // What comes under the pointer lights up again once it lets the carried text go.
        let carriedText = button == 0 && rustDragWindow != nil
        defer {
            if carriedText {
                rustDragWindow = nil
                hover(p)
            }
        }
        if button == 0, liftedRow, !buttonPressCancelled { clearRowPress() }
        if drawsRustPage { painter.scrollPaths?.follow(self) }
        if button == 0, painter.menu == nil {
            let tap = pressedChild == nil && !buttonPressCancelled && pressedSpoiler == nil && (!selectingText || painter.pressed == nil || painter.selection?.element === painter.pressed) && !selectionGrew
            let tab = rustHoldsTab, picks = tap || tab || liftedRow || painter.pressed?.kind == .stepSlider || painter.pressed?.kind == .segments || picksChart
            let local = pointerPress?.checksWindowHit == true ? painter.pressed.flatMap { windowPointerHit($0, at: p) } : nil
            if hostedPointer([[.int(1), .double(p.x), .double(p.y), local.map { .list([.double($0.x), .double($0.y)]) } ?? .null, .bool(!picks || local == nil && pointerPress?.checksWindowHit == true), .int(selectingText || swipePress ? 1 : clicks)]], at: p, modifiers: modifiers) || tab { return }
        }
        wakeHostedPage()
        if button == 0, Self.pressesRustField, pressedChild == nil { publishRustField(); offerRustSelection(); return }
        if button == 0 { heldCursor = nil }
        if button == 0 { pointerPress = nil }
        if painter.bar.isPressed {
            guard button == 0 else { return }
            releaseBar()
            return hover(p, cause: drawsRustPage ? nil : .content)
        }
        painter.bar.isFrozen = false
        if painter.menu != nil {
            if button == 0 { cancelPressedChild() }
            return tellEditMenu([.int(1), .double(Double(p.x)), .double(Double(p.y)), .null, .bool(false)])
        }
        if button == 0, swipePress { return }
        if let child = button == 0 ? pressedChild : secondaryChild {
            if button == 0 { pressedChild = nil } else { secondaryChild = nil }
            child.up(child.local(p), button: button, clicks: clicks, modifiers: modifiers)
            if self.child(p) !== child { hoverAfterScroll(p) } else { hoverAround(p) }
            return
        }
        cancelLongPress()
        if button == 0, bodyPointer(.up, p) {
            hover(p)
            return requestHostFrame(229)
        }
        if button == 0 { releaseGlass() }
        guard button == 0 else { return requestHostFrame(231) }
        offerSelection()
        selectingText = false
        requestHostFrame(232)
        if let e = pressedSpoiler {
            pressedSpoiler = nil
            if let under = pointed(at: p), under.element === e, under.text.isConcealed { uncover(e) }
            return
        }
        (painter.pressed, clearing) = (nil, false)
    }

    private func offerSelection() {
        defer { selectionGrew = false }
        guard let offer = Self.offerSelection else { return }
        if selectingText || selectionGrew {
            if offersSelected, let selected = ownSelectedText { offer(selected) }
        }
    }

    private func pasteSelection(at p: CGPoint) {
        guard let paste = Self.pasteSelection, let (e, local) = hit(p, Self.interactive), Field.takes(e), !e.style.disabled, !clears(e, at: local),
              !e.style.declinesFocus || rustFieldElement === e else { return }
        painter.selection = nil
        focus(nil)
        if pressInput(e, p, clicks: 0, modifiers: 0) { paste() }
    }

    private func select(_ p: CGPoint, clicks: Int, extending: Bool) -> Bool {
        if let selected = painter.selection, !selected.isEmpty, let text = selected.element, let pressed = hit(p, Self.interactive)?.element,
           textHost?.keepsTextSelection(in: text, pressing: pressed) == true || hostedPage?.selection(pressed, [.int(TextSelection.keep)]) != nil { return false }
        let found = hit(p) { takesText($0) || Self.interactive($0) }.flatMap { $0.element.style.selectable && Self.enabledText($0.element) ? $0 : nil }
        let pressed = pressTarget(p, Self.outranksText) == nil ? found : nil
        if extending, maySelect?() != false, let selection = painter.selection, let e = selection.element, let local = inside(p, of: e) {
            let isOnText = pressed?.element === e
            if isOnText || !selection.isEmpty {
                if let grown = hostedPage?.select(e, at: local, TextSelection.grow, selection.range, on: p)?.text { painter.selection = grown }
                if isOnText { selectionGrew = true }
                return isOnText
            }
        }
        painter.selection = nil
        guard maySelect?() != false, let (e, local) = pressed else { return false }
        painter.selection = hostedPage?.select(e, at: local, max(1, clicks), clicks > 1 ? type.hosted(e)?.text(at: local, in: e).link?.range : nil)?.text
        guard painter.selection != nil else { return false }
        selectingText = true
        return clicks > 1
    }

    public var selectedText: String? {
        if maySelect?() != false, let ownSelectedText { return ownSelectedText }
        return nested.values.lazy.compactMap(\.selectedText).first
    }

    var ownSelectedText: String? { painter.selection?.isEmpty == false ? hostedPage?.selectedText : nil }

    private var copyingScreen: Screen? {
        if textHost?.holdsHostedTextSelection == true || maySelect?() != false && painter.selection?.isEmpty == false { return self }
        return nested.values.lazy.compactMap(\.copyingScreen).first
    }

    func copy(_ text: String, ofSelection: Bool) {
        if textHost?.takesCopy(text, ofSelection: ofSelection) != true, !text.isEmpty { _ = Self.copyVisible(text) }
    }

    private func inputNear(_ p: CGPoint) -> Element? {
        guard let e = hit(p, { _ in true })?.element, e !== runtime.root else { return nil }
        return LoomInputLookup.near(e) { Field.takes($0) && !$0.style.disabled && !isBusy($0) ? $0 : nil }
    }

    private func reachesBody(at p: CGPoint) -> Bool {
        guard painter.bodies != nil else { return false }
        return runtime.request([.string("reachesBody"), .double(p.x), .double(p.y)], observing: true)?.firstFlag == true
    }

    func currentValue(_ style: ElementStyle) -> Double {
        guard let slot = style.binding, runtime.document.state.indices.contains(Int(slot)) else { return style.value }
        return runtime.slotValue(Int(slot)).asDouble ?? 0
    }

    public func pick(_ e: Element, _ index: Int) {
        hostActivation?(e)
        if Double(index) != currentValue(e.style) { change(e, .int(index)) }
        if let action = e.style.onTap { runtime.perform(action: action, on: e, arguments: [.int(index)], directInput: true) }
    }

    public func change(_ e: Element, _ value: Value) {
        if let slot = e.style.binding { runtime.set(slot: Int(slot), value) }
        if let action = e.style.onChange { runtime.perform(action: action, on: e, arguments: [value], directInput: true) }
        requestHostFrame(233)
    }

    func local(_ p: CGPoint, in e: Element) -> CGPoint? {
        guard painter.isTilted(e) else { return layer(e).inverse?.apply(p) }
        let shift = CGPoint(x: e.frame.minX - e.layerFrame.minX, y: e.frame.minY - e.layerFrame.minY)
        return inside(p, of: e).map { CGPoint(x: $0.x + shift.x, y: $0.y + shift.y) }
    }

    func inside(_ p: CGPoint, of e: Element) -> CGPoint? { hostedPage != nil && (painter.swipes.holds(e) || painter.isTilted(e)) ? rustPoint(p, in: e) : window(e).inverse?.apply(p) }

    public func opensTextMenuOfHost(at p: CGPoint) -> Bool {
        if let child = childTarget(p)?.screen { return child.opensTextMenuOfHost(at: child.local(p)) }
        guard menu(p, ofHostOnly: true) else { return false }
        parent?.underPointer.filter { $0 !== self }.forEach { $0.painter.selection = nil }
        return true
    }

    func menu(_ p: CGPoint, ofHostOnly: Bool = false) -> Bool {
        if let hit = textActionHit(at: p) {
            if let e = hit.element, painter.selection?.isEmpty == false, let local = inside(p, of: e), hostedPage?.isSelected(e, at: local) == true,
               let pointed = hostedPage?.text(e, at: local), textHost?.opensTextMenu(e, at: local, pointed, anywhere: textMenuKind(e, pointed) == .anywhere) == true {
                hideTooltips()
                return true
            }
            if ofHostOnly { return false }
            hit.perform("menu", in: runtime)
            return true
        }
        let occluder = document.meta["textInteractionOccluder"]?.asString ?? ""
        var covered = false, pointed: PointedText?
        wakeForHit()
        let found = uncoveredHit(p) { e, local in
            covered = covered || !e.style.id.isEmpty && e.style.id == occluder
            return e.opensMenu || Field.takes(e) && e.kind != .keyEntry && !e.style.disabled || !covered && offersCopy(e, at: local, &pointed)
        }
        guard var (e, local) = found, !isBusy(e) else { return !ofHostOnly && startsRightDrag(at: p) }
        if e.kind == .text, !e.opensMenu {
            if let pointed, openCopyMenu(e, pointed, local, p, ofHostOnly: ofHostOnly) { return true }
            if ofHostOnly { return false }
            guard let owner = e.menuOwner else { return startsRightDrag(at: p) }
            (e, local) = (owner, inside(p, of: owner) ?? .zero)
        }
        if ofHostOnly { return false }
        guard let action = e.style.onMenu else { editMenu(e, p); return true }
        guard !yields(e, at: p) else { return false }
        if !startsRightDrag(at: p) { showMenu(e, action, local, p) }
        return true
    }

    public func openFocusedMenu() {
        hideTooltips()
        guard painter.menu == nil, !isUnderMenu else { return }
        if let child = keyboardChild { return child.openFocusedMenu() }
        guard let e = rustFieldElement ?? focused, !isBusy(e) else { return }
        if let shown = typedField, !Field.takesKeys(e), !e.style.disabled, !e.opensMenu {
            guard let caret = caret(shown.session, Int(shown.caret)..<Int(shown.caret)), let p = placement.inverse?.apply(CGPoint(x: caret.minX, y: caret.maxY)) else { return }
            return editMenu(e, p, placing: false)
        }
        let p = layer(e).apply(CGPoint(x: e.layerFrame.width / 2, y: e.layerFrame.height / 2))
        guard let owner = e.menuOwner, let action = owner.style.onMenu, !isBusy(owner), !yields(owner, at: p),
              let local = inside(p, of: owner) else { return }
        if let stage = RenderWindows.holding(top).stage {
            return stage.handling(1, placement.apply(p), button: 1, clicks: 1, modifiers: 0) { showMenu(owner, action, local, p) }
        }
        showMenu(owner, action, local, p)
    }

    public func showMenu(_ e: Element, _ action: Int32, _ local: CGPoint, _ p: CGPoint) {
        menuPoint = p
        var arguments: [Value] = []
        if e.style.menuPoint {
            let at = e.kind == .segments ? self.local(p, in: e) : nil
            let segment = at.flatMap { LoomSegmentsGeometry.slot(at: $0.x, frames: segmentFrames(of: e)) }
            arguments = [.double(Double(local.x)), .double(Double(local.y)), .double(Double(p.x)), .double(Double(p.y)), .int(segment ?? -1)]
        }
        runtime.perform(action: action, on: e, arguments: arguments, directInput: true)
        requestHostFrame(235)
    }

    private func textMenuKind(_ e: Element, _ pointed: PointedText?) -> LoomTextMenuKind? { LoomTextMenuKind.of(e) { pointed?.hasLinks == true } }

    private func offersCopy(_ e: Element, at local: CGPoint, _ pointed: inout PointedText?) -> Bool {
        guard e.kind == .text, maySelect?() != false, e.style.secretText.isEmpty else { return false }
        pointed = hostedPage?.text(e, at: local)
        return textMenuKind(e, pointed) != nil
    }

    private func openCopyMenu(_ e: Element, _ pointed: PointedText, _ local: CGPoint, _ p: CGPoint, ofHostOnly: Bool) -> Bool {
        guard pointed.isInside, !pointed.touchesSpoiler else { return false }
        if ofHostOnly, let held = hostedPage?.selection(e) { painter.selection = held.text }
        let anywhere = textMenuKind(e, pointed) == .anywhere
        if let opened = textHost?.opensTextMenu(e, at: local, pointed, anywhere: anywhere) {
            if opened { hideTooltips() }
            return opened
        }
        if ofHostOnly { return false }
        let link = pointed.link
        var range: Range<Int>?
        let held = painter.selection?.isEmpty == false && hostedPage?.selection(e) != nil ? ownSelectedText : nil
        if held == nil, let link {
            range = link.range
        } else if held == nil, anywhere {
            let word = hostedPage?.select(e, at: local, TextSelection.look)
            range = word.flatMap { $0.isCovered && !$0.text.selected.allSatisfy(\.isWhitespace) ? $0.text.range : nil }
        } else if held == nil {
            return false
        }
        hideTooltips()
        if e.style.selectable, let range, !range.isEmpty { painter.selection = hostedPage?.select(e, at: local, TextSelection.set, range)?.text }
        let p = placement.apply(p)
        showEditMenu(PageMenu(copied: link?.target ?? held ?? range.flatMap { LoomShownTextSelection.copy(in: pointed.text, utf8: $0) } ?? pointed.text), at: p, link: link != nil)
        requestHostFrame(236)
        return true
    }

    private func editMenu(_ e: Element, _ p: CGPoint, placing: Bool = true) {
        hideTooltips()
        painter.selection = nil
        focus(nil)
        guard readiesEdits(e, at: p, placing: placing) else { return }
        let at = placement.apply(p)
        if !spellingMenu(e, over: placing ? typedField.flatMap { index($0.session, at) } : nil, at: at) { showEditMenu(PageMenu(typed: menuField), at: at) }
        requestHostFrame(200)
    }

    @discardableResult
    public func scroll(_ p: CGPoint, dx: Double, dy: Double, precise: Bool, modifiers: UInt32 = 0) -> Bool {
        wakeHostedPage(byWheel: true)
        announce(.wheel(dx: dx, dy: dy, precise: precise, momentum: false), at: p)
        dismissTooltips()
        endGlide()
        if !precise { Self.touchedScroll = nil; top.scrollingByTouch = false }
        scrollModifiers = modifiers
        if precise {
            let now = clock.now
            painter.swipes.noteWheel(at: now)
            if !top.scrollingByTouch || wheelPath.last == nil { wheelPath.follow(p, now, within: scrollRouter.gestureTimeout) }
            if let owner = wheelPath.owner, !owner.isPager || !fieldIsVisible(owner) || isBusy(owner) {
                wheelPath.owner = nil
                scrollRouter.reset()
            }
        } else {
            wheelPath = WheelPath()
        }
        if top.painter.menu != nil { return true }
        let finger = top.scrollingByTouch
        if finger, let taker = wheelPath.taker, isNested(taker), wheelPath.screens.allSatisfy(isNested) {
            if painter.rowPins != nil { _ = childTarget(p, capturedOnly: true) }
            return passWheel(HostWheel(dx: dx, dy: dy), at: p) { _ in nil }
        }
        if finger, wheelPath.holdsRust, wheelPath.owner == nil, !holdsPagingAxis,
           let moved = turnRustPage(p, dx: dx, dy: dy, precise: true, routed: true) { return moved }
        if leafPage, !runtime.scrollHandlers, let moved = turnRustPage(p, dx: dx, dy: dy, precise: precise) { return moved }
        let routed = !painter.isStage && hosting.map { $0.parent.isBusy($0.element) } != true
        if routed, !drawing { finishOpening() }
        var query: [Value] = [.string("wheelTargets"), .double(p.x), .double(p.y), .double(dx), .double(dy)]
        let swipes = precise && Self.reportsLift && !holdsPagingAxis && document.uses(.reveal, .onSwipe)
        if routed, !(swipes && painter.swipes.tracks), canTurnPager(dx: dx, dy: dy) {
            let owner = wheelPath.owner?.scrollInstance.map { Value.int(Int(truncatingIfNeeded: $0)) }
            query += [owner ?? .null, .bool(holdsPagingAxis), .bool(precise), swipes ? .bool(painter.swipes.mayBeginRow(dx: dx, dy: dy)) : .null]
        }
        var route = routed ? runtime.request(query, observing: true) : nil
        func target() -> Element? {
            guard let id = route?.integer(8), id != .max else { return nil }
            return runtime.projectedElement(instance: id)
        }
        let container = target(), handlerID = route?.integer(8), handler = handlerID.flatMap { $0 == .max ? nil : runtime.projectedElement(instance: $0) }, swallower = target()
        let tokens = route?.byte() == 1
        let first = childTarget(p, handler: handlerID), under = first?.screen
        let changes = (runtime.changeCount, under?.runtime.changeCount)
        let pointerChanged = hoveredChild !== under || (under == nil ? pointer != p : childPointer != p)
        latchWheel(over: under, at: p)
        if let child = under, !finger {
            enterChild(child, at: p)
            if pressedChild == nil { hoverAround(p) }
        }
        let isSettled = (finger || !pointerChanged) && changes == (runtime.changeCount, under?.runtime.changeCount)
        let isPassed = wheelPath.owner == nil && passWheel(HostWheel(dx: dx, dy: dy, precise: precise), at: p) { passed in
            let next = passed.isEmpty && isSettled ? first : childTarget(p, handler: handlerID, under: passed)
            guard let next, next.wheel else { return nil }
            return swallower == nil || next.screen.hostElement.map { painter.below(swallower, $0) } == true ? next.screen : nil
        }
        if isPassed { return true }
        if !tokens, swallower != nil {
            if pointerChanged { hoverAfterScroll(p) }
            return true
        }
        let receiver = tokens || wheelPath.holdsRust ? nil : handler
        if receiver != nil, container == nil, wheelPath.owner != nil { return false }
        if let flags = route?.byte(), flags & 4 == 0 {
            if refusesWheel?(p, HostWheel(dx: dx, dy: dy, precise: precise)) == true { return true }
            if flags & 2 != 0 { scrollRouter.claim(at: clock.now) } else { scrollRouter.reset() }
            wheelPath.owner = target()
            let moved = route?.isAtEnd == false
            var chain: [Value] = []
            while let id = route?.integer(8), let offset = route?.double(), let pager = runtime.projectedElement(instance: id) {
                userScrolled()
                prepareScroll(pager, fromAction: false)
                chain.append(.list([.int(Int(truncatingIfNeeded: id)), .double(offset)]))
            }
            if !chain.isEmpty { hostedPage?.turnPagers(chain, within: scrollRouter.gestureTimeout) }
            if moved || parent == nil && pointerChanged { hoverAfterScroll(p) }
            return flags & 1 != 0
        }
        if !painter.isStage, container != nil || tokens || wheelPath.holdsRust || runtime.scrollHandlers || hostedPage?.usesSwipes == true || leafPage,
           let moved = turnRustPage(p, dx: dx, dy: dy, precise: precise, routed: true, heard: receiver != nil) { return moved }
        if refusesWheel?(p, HostWheel(dx: dx, dy: dy, precise: precise)) == true { return true }
        if precise, parent == nil {
            let vertical = abs(dy) >= abs(dx)
            stretchEdge(p, by: vertical ? dy : dx, vertical: vertical)
        }
        if parent == nil && pointerChanged { hoverAfterScroll(p) }
        return false
    }

    private func prepareScroll(_ e: Element, fromAction: Bool) {
        if runtime.hasGeometryBindings { wakeForReading() }
        if !fromAction {
            scrollActions.cancel(e)
            hostingView?.preservePendingScroll(e)
            hostedPage?.isAwake = true
        }
        _ = e.takeRevealAnimation()
    }

    public func apply(_ offset: CGFloat, to e: Element, fromAction: Bool = false) {
        prepareScroll(e, fromAction: fromAction)
        if e.kind != .hscroll {
            e.settleScroll(at: offset)
            if !fromAction { painter.scrolled = (e, clock.now) }
        } else if e.isPager {
            if hostedPage == nil { _ = updateHostedPage(shownSize, scale: scale, time: clock.now) }
            if let page = hostedPage, let id = page.handles([e]).first?.id {
                page.turnPagers([.list([.int(id), .double(offset)])], within: scrollRouter.gestureTimeout)
            }
        } else {
            e.scrollOffset.x = offset
        }
    }

    var bar: ScrollBar { painter.bar }

    private func showBar(_ found: Element?) -> Bool {
        if painter.bar.isPressed { return true }
        if let old = painter.bar.show(found) { painter.scrolled = (old, clock.now) }
        return found != nil
    }

    private func pressBar(at p: CGPoint) -> Bool {
        guard let e = painter.bar.press(in: self) else { return false }
        scrollActions.cancel(e)
        _ = closeSwipes()
        cancelLongPress()
        (pressedChild, painter.pressed, swipePress, selectingText) = (nil, nil, false, false)
        exitChildren(at: p)
        _ = painter.bar.show(e)
        hover(p)
        return true
    }

    private func releaseBar() {
        for child in nested.values { child.releaseBar() }
        if painter.bar.isPressed || drawsRustPage && painter.bar.isFrozen { painter.bar.release() }
    }

    public enum Pinch: UInt32 {
        case began, changed, ended, cancelled
        var isLast: Bool { self == .ended || self == .cancelled }
        var phase: LoomEventPhase { ([.began, .changed, .ended, .cancelled] as [LoomEventPhase])[Int(rawValue)] }
    }

    private struct PinchRoute {
        var child: Screen?
        var reachesHost = false
        var point = CGPoint.zero
    }

    public func cancelPinch() {
        for kind in [LoomEventKind.magnify, .rotate] {
            guard let route = pinches[kind] else { continue }
            if let child = route.child {
                pinches[kind]?.child = nil
                child.cancelPinch()
            } else if gestures.pinchTarget(for: kind) != nil || route.reachesHost {
                self.route(kind, route.point, by: 0, .cancelled)
            }
        }
    }

    public func pinch(_ p: CGPoint, by magnification: Double, _ phase: Pinch) { route(.magnify, p, by: magnification, phase) }

    public func twist(_ p: CGPoint, by degrees: Double, _ phase: Pinch) { route(.rotate, p, by: degrees, phase) }

    private func route(_ kind: LoomEventKind, _ p: CGPoint, by amount: Double, _ phase: Pinch) {
        wakeHostedPage()
        var route = pinches[kind] ?? PinchRoute()
        if phase == .began {
            route.child = pointerPinchTarget(kind) == nil ? child(p) : pressedChild
            route.reachesHost = route.child == nil && hostPinch != nil
        }
        let child = route.child, reachesHost = route.reachesHost
        if phase.isLast { (route.child, route.reachesHost) = (nil, false) }
        if child == nil { route.point = p }
        pinches[kind] = route
        if let child { return child.route(kind, child.local(p), by: amount, phase) }
        if let hostPinch {
            if reachesHost { hostPinch(kind, p, amount, phase) }
        } else {
            _ = kind == .rotate ? rotate(p, by: amount, phase) : magnify(p, by: amount, phase)
        }
    }

    @discardableResult
    func magnify(_ p: CGPoint, by magnification: Double, _ phase: Pinch) -> Bool { gestureMagnify(at: p, phase: phase.phase, magnification: magnification) }

    @discardableResult
    func rotate(_ p: CGPoint, by degrees: Double, _ phase: Pinch) -> Bool { gestureRotate(at: p, phase: phase.phase, degrees: degrees) }

    private func pointerPinchTarget(_ kind: LoomEventKind) -> Element? {
        if let pressedChild {
            guard nested.values.contains(where: { $0 === pressedChild }) else { return nil }
            return pressedChild.pointerPinchTarget(kind)
        }
        return activePointerTarget { LoomPinchRule.action(kind, on: $0) != nil }
    }

    private func endStoppedInput() {
        if let pressed = painter.pressed, pressed.kind == .button || clearing, pressed.style.disabled || isBusy(pressed) {
            cancelLongPress()
            painter.pressed = nil
            buttonPressCancelled = true
        }
    }

    private func layout(in viewport: CGSize) -> Element {
        let rows = session.rowGeneration, root = session.layout(in: viewport)
        if rows != session.rowGeneration { rowsChanged?() }
        syncInputs()
        return root
    }

    private func syncInputs() {
        guard shown else { return }
        for (name, text) in pendingFieldText { setText(name, text) }
        guard !secretInputs.isEmpty else { return }
        let nested = refreshingInputs
        refreshingInputs = true
        defer { refreshingInputs = nested }
        var count: Int
        repeat {
            count = secretInputs.count
            for (name, input) in secretInputs where secretInputs[name] === input { input.refresh(canAttach: !nested) }
        } while secretInputs.count != count
    }

    public func relayout() { _ = layout(in: size) }

    func finishOpening() {
        guard session.awaitsRows else { return }
        session.buildAllRows()
        relayout()
    }

    static func chain(_ e: Element) -> UnfoldFirstSequence<Element> { sequence(first: e) { $0.parent } }

    public func window(_ e: Element) -> Affine { swipedPlace(e, at: e.frame) ?? place(painter.pose(e), of: e) }

    public func layer(_ e: Element) -> Affine { swipedPlace(e, at: e.layerFrame) ?? place(painter.layer(e), of: e) }

    private func place(_ own: Affine, of e: Element) -> Affine {
        var pose = own, child = e
        while let x = child.parent {
            if let dy = x.pinnedShift(of: child) { pose = pose.then(.translation(0, Double(dy))) }
            pose = pose.inside(x, painter.bodies)
            if !x.kind.isTransparent { pose = pose.then(painter.pose(x)) }
            child = x
        }
        return pose
    }

    func isShown(_ e: Element) -> Bool { e.isShown(in: runtime.root) }

    private func focus(_ e: Element?) {
        forgetWantedInput()
        if let e, painter.isHosted(e) {
            focus(nil)
            return hostFocuses(e)
        }
        if hostFocusTarget != nil {
            hostFocusTarget = nil
            requestHostFrame(239)
        }
        guard let e else { return }
        closeOwnMenu()
        openInput(e)
    }

    func layoutChanges() {
        if drawsRustPage, runtime.hasPendingChanges { wakeHostedPage() }
        guard runtime.hasPendingChanges else { return }
        keepElements()
        _ = layout(in: size)
    }

    func fieldIsVisible(_ e: Element?) -> Bool { e.map { LoomFocusTraversal.isVisible($0, in: runtime) } ?? false }

    func forEachVisibleField(_ body: (Element) -> Void) {
        guard var fields = runtime.request([.string("fieldOrder")], observing: true) else { return }
        while let instance = fields.integer(8) {
            if let e = runtime.projectedElement(instance: instance), e.kind != .timePicker, fieldIsVisible(e) { body(e) }
        }
    }

    static let tabKinds = Field.kinds.union([.timePicker])

    func clears(_ e: Element, at local: CGPoint) -> Bool { e.kind == .searchField && drawsRustPage && hostedPage?.clears(e, at: local) == true }

    func keep(_ e: Element, _ text: String, kind: String) {
        if let key = FieldTexts.key(e) { store(key, text) }
        if let slot = e.style.binding { runtime.set(slot: Int(slot), .string(text)) }
        guard let action = e.style.onChange else { return }
        let change: Value = e.style.secretField.isEmpty ? .record(["code": .string(text), "kind": .string(kind)]) : LoomSecretEdit.report(text, kind: .string(kind))
        runtime.perform(action: action, on: e, arguments: [change])
    }

    public func leadPage() -> UInt64? {
        let reason = updateHostedPage(size, scale: scale, time: clock.now)
        isLed = reason == nil
        if let reason { _ = decline(reason); return nil }
        _ = stirHostedPage()
        return hostedPage?.handle
    }

    public func askAgain() { if isLed, stirHostedPage() { redraw(61) } }

    public func pageTypes(_ told: [UInt8]) {
        var told = LoomRustReader(told, start: 1)
        guard let page = told.integer(8), let child = nested.values.first(where: { $0.toldPage == page }) else { return }
        let editor = told.integer(8).flatMap { field in told.integer(8).map { Value.list([page, field, $0].map { .int(Int(truncatingIfNeeded: $0)) }) } }
        let field = editor.flatMap(child.runtime.editingField)
        child.pageLeftInput = field == nil
        child.hostFocus?(field)
        child.pageLeftInput = false
    }

    func stirHostedPage() -> Bool { runtime.request([.string("mediaChanged"), .list([]), .bool(true)]) != nil }

    private func follow(window told: [UInt8]) {
        let numbers = stride(from: 0, to: told.count, by: 8).map { at in Double(bitPattern: Self.whole(told[at ..< at + 8])) }
        let room = CGSize(width: numbers[0], height: numbers[1]), time = numbers[3]
        arranged?(room, numbers[2], time)
        enter(room, scale: numbers[2], time: time)
        takeUpdates(in: room)
        layoutChanges()
        catchFlights()
    }

    private func enter(_ room: CGSize, scale: Double, time: Double) {
        let resumingFrames = !shown
        (size, shown) = (room, true)
        follow(scale: scale)
        clock.advance(to: time, resumingFrames: resumingFrames, with: top.clock, holdsTimers: clockHoldsTimers)
        if top === self { flights?.step(at: time, in: self) }
        followFlights(of: top)
        if hasFireTimer || presentsMedia { supplyTimerWall(); presentsMedia = false }
    }

    private func catchFlights() {
        guard let flights = painter.flights else { return }
        if flights.update(self) { _ = updateHostedPage(size, scale: scale, time: clock.now) }
        layoutChanges()
    }

    private var awaitsAnswer: Bool {
        painter.flights != nil || nested.values.contains(where: \.awaitsAnswer) || raised.values.contains { $0.presented != nil && $0.screen.runtime.hasPendingChanges }
    }

    private static func whole(_ bytes: ArraySlice<UInt8>) -> UInt64 { bytes.reversed().reduce(0) { $0 << 8 | UInt64($1) } }

    private func answerReader(_ question: [UInt8]) {
        func whole(_ from: Int, _ count: Int = 8) -> UInt64 { Self.whole(question[from ..< from + count]) }
        if question.count > 34, question[0] == 1, question[1] <= 1, let slot = String(bytes: question[34...], encoding: .utf8) {
            let sides = [2, 10, 18, 26].map { Double(bitPattern: whole($0)) }, reads = loom_access_screen_reader()
            guard sides.allSatisfy(\.isFinite) else { return }
            var nodes = Self.placeHosts(slotNodes(slot, readsSensitive: reads, in: CGRect(x: sides[0], y: sides[1], width: sides[2], height: sides[3]), waits: question[1] == 1), readsSensitive: reads)
            Access.joinHosts(&nodes)
            slotRows[slot] = Dictionary((question[1] == 1 ? [] : nodes).map { (Described(id: $0.id | Access.hostRow, part: $0.part), $0) }, uniquingKeysWith: { first, _ in first })
            for node in nodes { node.send(marked: Access.hostRow) }
        } else if question.count >= 25, question[0] == 2, let text = String(bytes: question[25...], encoding: .utf8) {
            described = slotRows.values.reduce(into: [:]) { $0.merge($1) { $1 } }
            perform(whole(1), part: UInt32(whole(9, 4)), action: UInt32(whole(13, 4)), value: Double(bitPattern: whole(17)), text: text)
        }
    }

    private func answerWindow(_ question: [UInt8]) -> [UInt8]? {
        if question.first == 1 || question.first == 2 { answerReader(question) }
        if question == [3] { return Array((inputCaptureHint ?? PointerLock.hint ?? "").utf8) }
        if question.first == 6 || question.first == 7 { return located?(question) }
        if question.first == 5 { return offered.map { let answer = $0(Array(question.dropFirst())); return [answer.flags] + (answer.cursor.map { [UInt8(CursorName.kind($0)), 0, 0, 0] } ?? []) } }
        guard question.first == 4, question.count == 33, !isAnswering else { return nil }
        isAnswering = true
        defer { isAnswering = false }
        follow(window: Array(question.dropFirst()))
        var pages: [(slot: String, page: UInt64, passes: Bool)] = [], seated: [String: Screen] = [:], isShielded = painter.leavesOutProtected
        for item in runtime.projectedMedia {
            let slot = Painter.source(item)
            guard !pages.contains(where: { $0.slot == slot }), let child = inLayers[slot] ?? embedded?(slot) else { continue }
            child.isLed = true
            child.enter(seat(child, in: item), scale: scale, time: clock.advanced)
            seated[slot] = child
            guard child.permitsRustDisplay else { isShielded = true; continue }
            _ = child.updateHostedPage(child.size, scale: scale, time: clock.now)
            child.catchFlights()
            child.toldPage = child.hostedPage?.handle
            if let page = child.toldPage { pages.append((slot, page, child.passesThroughNonInteractive)) }
        }
        (nestedBefore, nested, slotRows) = ([:], seated, slotRows.filter { seated[$0.key] != nil })
        func bytes(_ number: some FixedWidthInteger) -> [UInt8] { stride(from: 0, to: number.bitWidth, by: 8).map { UInt8(truncatingIfNeeded: number >> $0) } }
        func text(_ text: String) -> [UInt8] { bytes(UInt32(text.utf8.count)) + Array(text.utf8) }
        func numbers(_ numbers: Double...) -> [UInt8] { numbers.flatMap { bytes($0.bitPattern) } }
        var planes: [[UInt8]] = lifted.sorted { $0.key < $1.key }.compactMap { slot, owner in owner.hostedPage?.handle.map { text(slot) + [0] + bytes($0) } }
        for (slot, layer) in raised.sorted(by: { $0.key < $1.key }) {
            if let part = layer.presented {
                let source = layer.screen
                guard source.permitsPresentation else { continue }
                if source !== self, !seated.values.contains(where: { $0 === source }) { supplyPresentedWall(source) }
                _ = source.updateHostedPage(source.size, scale: scale, time: clock.now)
                guard let page = source.hostedPage, let handle = page.handle, let root = page.handles([part.element]).first else { continue }
                planes.append(text(slot) + [3] + bytes(handle) + bytes(Int64(root.id)) + numbers(part.origin.x, part.origin.y) + [part.isForeground ? 1 : 0])
                if !part.isForeground, source.document.has(.media) { planes.append(text(slot) + [6] + bytes(handle)) }
            } else if let owner = layer.screen.hostedPage?.handle {
                planes.append(text(slot) + (layer.plane.host.map { [2] + bytes(owner) + bytes(Int64($0)) } ?? [1] + bytes(owner)))
            }
        }
        for (slot, (dust, blink)) in wordLayers.sorted(by: { $0.key < $1.key }) {
            if let (ink, time) = blink, !isReadSecretly {
                planes.append(text(slot) + [4] + bytes(ink) + numbers(time.lowerBound - clock.mediaOffset, time.upperBound - time.lowerBound))
            }
            guard let layer = dust, let ink = layer.contentsTint.flatMap(Ink.init) else { continue }
            var entry = text(slot) + [5] + numbers(layer.bounds.width, layer.bounds.height) + bytes(ink.packed) + numbers(layer.time()) + [layer.isFrozen ? 1 : 0] + bytes(UInt32(layer.words.count))
            for word in layer.words {
                entry += numbers(word.rect.minX, word.rect.minY, word.rect.width, word.rect.height, word.births) + bytes(UInt64(word.seed)) + numbers(word.from, word.until)
            }
            planes.append(entry)
        }
        if showsGuarded { isShielded = true }
        if awaitsAnswer { askAgain() }
        return bytes(UInt32(pages.count)) + pages.flatMap { text($0.slot) + bytes($0.page) + [$0.passes ? 3 : 2] } + [(holdsViews ? 1 : 0) | (isShielded ? 2 : 0) | (LoomTypingHold.isWaiting ? 4 : LoomTypingHold.hasOpened ? 8 : 0)] + bytes(UInt32(planes.count)) + planes.flatMap { $0 }
    }

    func submitSecret(_ name: String, _ text: String) {
        secretInputs[name]?.field.onSubmit?(text)
        submitted?(name, text)
    }

    func submit(_ e: Element, _ text: String) {
        guard !e.style.disabled, !isBusy(e) else { return }
        let text = FieldTexts.value(text, for: e)
        guard e.kind != .codeField || text.count == Field.limit(e) else { return shakeEmptyCell(e) }
        if !e.style.secretField.isEmpty { submitSecret(e.style.secretField, text) }
        if let action = e.style.onTap { runtime.perform(action: action, on: e, arguments: e.style.secretField.isEmpty ? [.string(text)] : [], directInput: true) }
    }

    private func shakeEmptyCell(_ e: Element) {
        guard !e.style.disabled, let id = hostedPage?.handles([e]).first?.id else { return }
        findRustField(.int(id), 2)
    }

    func input(_ key: String, secretOnly: Bool = false) -> Element? {
        guard var field = runtime.request([.string("fieldOrder"), .string(key), .bool(secretOnly)], observing: true),
              let instance = field.integer(8) else { return nil }
        return runtime.projectedElement(instance: instance)
    }

    private func textKey(_ name: String) -> FieldTexts.Key? {
        if secretInputs[name] != nil { return .secret(name) }
        guard shown, let e = input(name) else { return nil }
        return e.style.secretField == name ? .secret(name) : .id(name)
    }

    func text(_ key: String) -> String { pendingFieldText[key] ?? textKey(key).map { painter.texts[$0] } ?? "" }

    func setText(_ key: String, _ text: String, caret: Int? = nil) {
        guard let target = textKey(key) else { pendingFieldText[key] = text; return }
        pendingFieldText[key] = nil
        setText(target, text, caret: caret)
    }

    private func store(_ key: FieldTexts.Key, _ text: String) {
        painter.texts[key] = text
        if case let .secret(name) = key { hostedPage?.writeSecret(text, to: name) }
    }

    func setText(_ key: FieldTexts.Key, _ text: String, caret: Int? = nil) {
        if case let .secret(name) = key, shown, let e = input(name, secretOnly: true) { store(key, FieldTexts.value(text, for: e)) }
        else { painter.texts[key] = text }
        requestHostFrame(246)
    }

    func submit(_ key: String) { if let e = input(key) { submit(e, painter.texts.text(e)) } }

    @discardableResult
    func focus(on key: String, selectAll: Bool = false) -> Bool { input(key).map { !$0.style.disabled && focus($0, selectAll: selectAll) } == true }

    func blurAll() { top.leaveRust(); top.blur() }

    func focus(_ e: Element, selectAll: Bool) -> Bool {
        guard painter.isHosted(e) else {
            if !waitsForInput { focus(nil) }
            return openInput(e, selectAll: selectAll && e.kind != .timePicker)
        }
        blurAll()
        focus(e)
        return true
    }

    func clearQueries() -> Bool {
        let grown = type.grown
        guard !grown.isEmpty else { return false }
        type.grown = []
        var changed = false
        for (e, untouched, end) in grown where fieldIsVisible(e) {
            e.scrollOffset.y = end
            let newer = e.style.binding.map { runtime.slotValue(Int($0)).text != e.style.text } ?? false
            if untouched, !newer, !painter.texts.text(e).isEmpty {
                empty(e)
                changed = true
            }
        }
        return changed
    }

    private func empty(_ e: Element) {
        if !e.style.secretField.isEmpty { return keep(e, "", kind: "delete") }
        if let key = FieldTexts.key(e) {
            painter.texts[key] = ""
            typed?(key.name, "", 0)
            return
        }
        if let slot = e.style.binding { runtime.set(slot: Int(slot), .string("")) }
        if let action = e.style.onChange { runtime.perform(action: action, on: e, arguments: [.string("")], directInput: true) }
    }

    func publish() {
        if parent == nil, RenderWindows.current.stage?.publishText(on: self) == true { return }
        if parent != nil || nested.values.contains(where: \.editing) { return }
        RenderWindows.current.publish(RenderedField(session: 0))
    }

    func trace(_ field: RenderedField, undo: Int) {
        guard Log.verbose else { return }
        let caret = field.frame
        let line = "field \(field.session) \(field.isSecret ? "secure" : field.text.debugDescription) selection \(field.anchor)..\(field.caret) marked \(field.marked.map { "\($0.lowerBound)..\($0.upperBound)" } ?? "none") undo \(undo) caret \(caret.minX) \(caret.minY) \(caret.width) \(caret.height)"
        if line != traced { Log.warn(line) }
        traced = line
    }

    public func edit(_ sent: UInt32, session asked: UInt32, range: Range<Int>?, text: String, selected: Range<Int>?) {
        let isRepeat = sent == Self.repeatedText, kind = isRepeat ? 0 : sent
        if kind == 0, top.painter.menu != nil {
            top.tellEditMenu([.int(12), .string(text)])
            return requestHostFrame(247)
        }
        if let typist = Self.rustTypist { return typist.rustEdit(kind, session: asked, range: range, text: text, selected: selected) }
        if kind == 0, text.count == 1, typeIntoGame(text.lowercased(), isRepeat: isRepeat) { requestHostFrame(248) }
    }

    private func typeIntoGame(_ letter: String, isRepeat: Bool) -> Bool {
        guard !keepsShortcuts else { return false }
        if let child = keyboardChild, child.typeIntoGame(letter, isRepeat: isRepeat) { return true }
        return playKey(letter, modifiers: isRepeat ? 32 : 0) != nil
    }

    public func fieldFrame(_ session: UInt32) -> CGRect? { caret(session, nil) }

    public func paste(_ text: String) {
        top.closeEditMenus()
        Self.rustTypist?.rustEdit(4, session: 0, range: nil, text: text, selected: nil)
    }

    public func type(_ text: String) {
        hideTooltips()
        // Several digits that arrive as one piece are a paste into a code, as in a Swift field.
        if isRustTyping { return edit(text.count > 1 && rustFieldElement.map({ $0.kind == .codeField && !Field.secret($0) }) == true ? 4 : 0, session: 0, range: nil, text: text, selected: nil) }
        nested.values.first(where: \.editing)?.type(text)
    }

    static func codeCell(of e: Element, at local: CGPoint) -> Int? { LoomCodeCells(count: Field.limit(e), in: e.frame.size).index(at: local) }

    public static var beep: () -> Void = {}
    public static var copy: (String) -> Bool = { text in
        RenderWindows.current.copy(text)
        return true
    }

    #if os(Linux)
    static var offerSelection: ((String) -> Void)? = { RenderWindows.current.offerSelection($0) }
    static var pasteSelection: (() -> Void)? = { RenderWindows.current.pasteSelection() }
    #else
    static var offerSelection: ((String) -> Void)?
    static var pasteSelection: (() -> Void)?
    #endif

    static func copyVisible(_ text: String) -> Bool {
        Log.note("copied \(text.debugDescription)")
        return copy(text)
    }

    public static let editKeys = ["enter", "backspace", "delete", "left", "right", "up", "down", "home", "end", "tab", "escape", "pageup", "pagedown", "a", "c", "x", "z", "space"]
    public static let keys: [String] = [editKeys, "bdefghijklmnopqrstuwy0123456789".map(String.init), ["menu"], LoomKeyNames.signs, ["f11", "v"]].flatMap { $0 }
    static let documented = ["enter": "return", "backspace": "delete", "delete": "forwardDelete", "left": "left", "right": "right", "up": "up", "down": "down",
                                     "home": "home", "end": "end", "escape": "escape", "pageup": "pageUp", "pagedown": "pageDown", "space": "space"]

    var openMenu: PageMenu? { top.painter.menu.flatMap { $0.owner === self ? $0 : nil } }
    public var enclosing: Screen? { parent }
    public var viewport: CGSize { size }
    public var nestedScreens: [Screen] { Array(nested.values) }
    public var holdsKeyboard: Bool { isRustTyping || waitsForInput || focused != nil || nested.values.contains(where: \.holdsKeyboard) }

    public func unfocus() {
        if hostedPage?.keyTarget != nil { hostedPage?.focus(nil) }
        wantedFocus = nil
        leaveRust()
        focus(nil)
    }

    public var editing: Bool { isRustTyping || waitsForInput || keyTurn & 16 != 0 || nested.values.contains(where: \.editing) }

    public func show(_ values: [String: Value]) {
        updates.merge(values) { $1 }
        requestHostFrame(249)
    }

    @discardableResult
    public func send(_ name: String, _ arguments: [Value] = []) -> Bool { runtime.handle(name, arguments) }

    public func meta(_ key: String) -> Value? { openingMeta[key] ?? document.meta[key] }

    var playsFixture: Bool { probe != nil || painter.isFixture }

    public func localized(_ key: String) -> String { environment.localized(key) }

    func ink(_ name: String) -> Ink { type.palette.ink(.token(name), "text") }

    public func passEvent() { passed = true }

    public var isWriting: Bool { (activeEditor?.text ?? rustFieldElement.map(painter.texts.text))?.isEmpty == false || keyTurn & 32 != 0 || nested.values.contains(where: \.isWriting) }
    public var isComposingText: Bool { hasMarkedInput || nested.values.contains(where: \.isComposingText) }

    private func handles(_ name: String) -> Bool { (routesKeys || name != "key") && document.handlers.contains { $0.name == name } }

    public func offers(_ name: String, _ arguments: [Value]) -> Bool { offers(name, arguments, directInput: false) == true }

    func offers(_ name: String, _ arguments: [Value], directInput: Bool) -> Bool? {
        let outer = passed
        defer { passed = outer }
        passed = false
        return runtime.handle(name, arguments, directInput: directInput) ? !passed : nil
    }

    private func documentID(_ e: Element, _ handler: String) -> String? {
        handles(handler) && ([.textField, .searchField].contains(e.kind) || handler == "fieldKey" && e.kind == .keyEntry) ? LoomFocusTraversal.fieldId(e) : nil
    }

    private func offersKey(_ name: String, fieldID: String?, send: Bool = false, modifiers: UInt32) -> Bool? {
        let repeated = modifiers & 32 != 0
        let field = fieldID.flatMap { offers("fieldKey", [.string(name), .string($0), .bool(send), Self.modifiers(modifiers)], directInput: !repeated) }
        guard field != true, handles("key") else { return field }
        return offers("key", [.string(name), Self.modifiers(modifiers), .bool(repeated)], directInput: !repeated) ?? field
    }

    func documentTakes(_ name: String, typedInto e: Element?, modifiers: UInt32, window: (() -> Bool)?) -> Bool? {
        if let window {
            let outer = passed
            defer { passed = outer }
            passed = false
            if window() { return true }
            if passed { return false }
        }
        guard let e, let key = Self.fieldKey(name), let id = documentID(e, "fieldKey") else { return nil }
        return offersKey(key, fieldID: id, send: name == "enter" && (modifiers & 5 == 0 || modifiers & 16 != 0), modifiers: modifiers)
    }

    public func takesShortcut(_ name: String, modifiers: UInt32) -> Bool {
        guard allowsKeys, routesShortcutKeys, modifiers & 30 == 18, LoomKeyNames.shortcut(0, characters: name, modifiers: .control) != nil, !keepsShortcuts else { return false }
        if editing ? ["a", "c", "x", "z"].contains(name) : name == "c" && copyingScreen != nil { return false }
        if let child = keyboardChild, child.takesShortcut(name, modifiers: modifiers) { return true }
        guard Self.shortcutKeys(name, modifiers: modifiers).contains(where: { key in
            let fieldID = rustFieldElement.flatMap { documentID($0, "fieldKey") }
            return offersKey(key, fieldID: fieldID, modifiers: modifiers) == true
        }) else { return false }
        hideTooltips()
        requestHostFrame(250)
        return true
    }

    public func wantFocus(_ id: String, selectAll: Bool) {
        leavesRust = false
        if !asksRust, !runtime.hasPendingChanges { wakeHostedPage() }
        if runtime.hasPendingChanges || asksRust || !focusField(id, selectAll: selectAll) { wantedFocus = (id, selectAll) }
        requestHostFrame(251)
    }

    public func endEditing() {
        wantedFocus = nil
        leavesRust = isRustTyping
        requestHostFrame(252)
    }

    func focusField(_ id: String, selectAll: Bool) -> Bool {
        guard hasKeyboard(), var target = runtime.request([.string("firstEditor"), .string(id)], observing: true),
              let instance = target.integer(8), let found = runtime.projectedElement(instance: instance) else { return false }
        unrevealed = found
        return focus(found, selectAll: selectAll)
    }

    public func takes(_ name: String, modifiers: UInt32) -> Bool {
        guard allowsKeys else { return false }
        if showsMenu {
            key(name, modifiers: modifiers)
            return true
        }
        if name == "escape" ? endsOwnStep() : operate(name, modifiers: modifiers) { return true }
        if let child = keyboardChild, child.takes(name, modifiers: modifiers) { return true }
        guard let name = name == "tab" && document.functions.contains("ui.pass") ? name : Self.documented[name] else { return false }
        hideTooltips()
        requestHostFrame(253)
        passed = false
        if let taken = playKey(name, modifiers: modifiers) { return taken }
        return routesKeys && runtime.handle("key", [.string(name), Self.modifiers(modifiers), .bool(modifiers & 32 != 0)], directInput: modifiers & 32 == 0) && !passed
    }

    var markedKeys: [String: UInt32] = [:]
    func keepsKey(_ name: String, modifiers: UInt32, session: UInt32, marked: Bool) -> Bool {
        if marked || modifiers & 32 == 0 { markedKeys[name] = marked ? session : nil }
        return markedKeys[name] == session
    }

    public func key(_ name: String, modifiers: UInt32, window: (() -> Bool)? = nil) {
        guard allowsKeys else { return }
        hideTooltips()
        if painter.menu == nil, openMenu != nil { return top.key(name, modifiers: modifiers) }
        if name == "escape", cancelDrag() { return }
        let back = modifiers & 1 != 0
        requestHostFrame(254)
        if painter.menu != nil {
            if name == "enter", modifiers & 32 != 0 { return }
            let held = Self.flags(modifiers)
            let flags = [(held.contains(.shift), 1 << 17), (held.contains(.control), 1 << 18), (held.contains(.option), 1 << 19), (held.contains(.command), 1 << 20)].reduce(0) { $1.0 ? $0 | $1.1 : $0 }
            return tellEditMenu([.int(11), .string(name), .null, .int(flags)])
        }
        if !editing, let screen = copyingScreen {
            if name == "c" { return screen.copy(screen.ownSelectedText ?? "", ofSelection: true) }
            if modifiers & 31 == 1, name == "left" || name == "right",
               screen.hostedPage?.observe([.string("selectionKey"), .bool(name == "right")]) != nil { return }
        }
        if name == "escape", closeSwipes() { return }
        if let child = keyboardChild { return child.key(name, modifiers: modifiers, window: window) }
        if asksRust, hostHasFocus || isRustTyping || name == "tab" && hostingView?.isReachable == true { return rustKey(name, modifiers: modifiers, window: window) }
        if name == "tab" { return tab(back: back) }
        if !operate(name, modifiers: modifiers) { page(name, back: back, repeats: modifiers & 32 != 0) }
    }

    func handOverTab(back: Bool) -> Bool { sequence(first: self, next: \.parent).contains { $0.handsOverFocus?(self, back) == true } }

    private func tab(back: Bool) {
        session.realizeAllRows(containing: Self.tabKinds)
        let current = focused
        if let current, current === tabStop(back: !back), handOverTab(back: back) { return }
        guard let next = tabStop(after: current, back: back) else { return }
        focusControl(next, selectAll: true)
    }

    private func takeFocusReveal() -> Element? {
        defer { unrevealed = nil }
        return unrevealed.flatMap { $0 === focused ? $0 : nil }
    }

    public func focusControl(_ next: Element, selectAll: Bool = false) {
        if drawsRustPage, !Field.takes(next), next.kind != .timePicker { hostedPage?.focus(next); hostFocus?(next); return redraw(255) }
        if Field.takes(next) || next.kind == .timePicker { _ = focus(next, selectAll: selectAll) }
        else {
            focus(nil)
            hostFocusTarget = next
            requestHostFrame(256)
        }
        unrevealed = next
    }

    private var menuScreen: Screen? { painter.menu?.isReady == true ? self : nested.values.lazy.compactMap(\.menuScreen).first }

    private func menuNodes(_ menu: PageMenu) -> [Access.Node] {
        menu.rows.enumerated().map { index, row in
            Access.Node(element: runtime.root, screen: self, part: UInt32(index), role: .menuItem, frame: placement.bounds(row.frame), label: row.title,
                        enabled: row.enabled, focused: row.selected, allowed: .press, panel: menu.panel) { [weak self] action, _, _ in
                guard action == .press else { return }
                for kind in [0, 1] { self?.tellEditMenu([.int(kind), .double(Double(row.frame.midX)), .double(Double(row.frame.midY))] + (kind == 0 ? [.int(1)] : [.null, .bool(false)])) }
            }
        }
    }

    private var openPanel: AnyObject? { top.menuScreen?.painter.menu?.panel }

    func accessNodes(readsSensitive: Bool = loom_access_screen_reader(), in area: CGRect? = nil, isEmbedded: Bool = false) -> [Access.Node] {
        if let screen = menuScreen, let menu = screen.painter.menu { return screen.menuNodes(menu) }
        let current = focused ?? spoken, shown = placement.bounds(CGRect(origin: .zero, size: size))
        let mark = isEmbedded ? hostMark(in: area?.intersection(shown) ?? shown) : nil
        if isAccessibilityHidden, let mark { return [mark] }
        var nodes = rustNodes(readsSensitive: readsSensitive, in: area?.intersection(shown) ?? shown)
        if let takesAccess = accessHitTest() {
            for index in nodes.indices where nodes[index].screen === self && !nodes[index].frame.isEmpty && !takesAccess(CGPoint(x: nodes[index].frame.midX, y: nodes[index].frame.midY)) { nodes[index].frame = .zero }
        }
        if let first = mark ?? hostNode(in: area?.intersection(shown) ?? shown) { nodes.insert(first, at: 0) }
        if !nested.isEmpty, !isEmbedded { nodes = Self.placeHosts(nodes, readsSensitive: readsSensitive) }
        if !nested.isEmpty { Access.joinHosts(&nodes) }
        if !nodes.contains(where: \.focused), let current {
            let held = sequence(first: current, next: \.parent).lazy.map { e in
                nodes.indices.filter { index in
                    let node = nodes[index]
                    guard node.link == nil, node.part < Access.actionPart else { return false }
                    return e === self.spoken ? node.role != .text && sequence(first: node.element, next: \.parent).contains { $0 === e } : node.element === e
                }
            }.first { !$0.isEmpty }
            if let index = held?.first(where: { nodes[$0].on == true }) ?? held?.first { nodes[index].focused = true }
        }
        return nodes
    }

    public func release(except screen: Screen) {
        if screen !== self {
            if hostedPage?.keyTarget != nil { hostedPage?.focus(nil) }
            if isRustTyping { leaveRust() }
            focus(nil)
            releaseKeys()
        }
        for child in nested.values { child.release(except: screen) }
    }

    public func perform(_ node: Access.Node, _ action: Access.Action, value: Double, text: String) {
        guard node.panel === openPanel else { return }
        if node.owner != nil { return performHosted(node, action, value: value, text: text) }
        guard node.panel != nil else { return }
        if node.enabled || action == .reveal { node.act?(action, value, text) }
        requestHostFrame(257)
    }

    func page(_ name: String, back: Bool, repeats: Bool) {
        guard let hostedPage else { return }
        let move = { [weak hostedPage] in _ = hostedPage?.send([[.int(4), .string(name), .bool(repeats)]], at: .zero, modifiers: back ? UInt32(LoomModifierFlags.shift.rawValue) : 0) }
        if !repeats, name != "up", name != "down" { (frameRoot ?? self).clock.schedule(0, move) }
        else { move(); _ = runtime.adoptFrames(runtime) }
    }
}

extension Screen: LoomGestureHost {
    package var usesDirectInput: Bool { true }
    package var tracksPointer: Bool { get { painter.followsPointer } set { if newValue { painter.followsPointer = true } } }
    package func hit(_ e: Element, _ p: CGPoint, _ match: (Element) -> Bool) -> (Element, CGPoint)? { hit(p, match) }
    package func isInteractive(_ e: Element) -> Bool { Self.interactive(e) }
    package func isMirrored(_ e: Element) -> Bool { window(e).isMirrored }
    package func rect(of e: Element) -> CGRect { window(e).bounds(CGRect(origin: .zero, size: e.frame.size)) }
    package func pointInElement(_ p: CGPoint, of e: Element) -> CGPoint? { inside(p, of: e) }
    package func dragWillBegin() {
        cancelLongPress()
        painter.pressed = nil
    }
    package func dragDidEnd() { painter.followsPointer = false }
}

extension Screen: LoomSecretFieldHost {
    public func secretField(_ name: String) -> LoomSecretField {
        guard !name.isEmpty else { return LoomSecretField() }
        if let input = secretInputs[name] { return input.field }
        let field = LoomSecretField()
        bindSecretField(name, field)
        return field
    }

    public func bindSecretField(_ name: String, _ field: LoomSecretField) {
        guard !name.isEmpty, secretInputs[name]?.field !== field else { return }
        if let previous = secretInputs.updateValue(DesktopSecretInput(screen: self, name: name, field: field), forKey: name) { previous.field.detach(previous) }
        if shown && !drawing { syncInputs() }
    }
}
