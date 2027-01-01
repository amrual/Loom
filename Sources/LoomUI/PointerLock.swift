import Foundation
import LoomCore

final class LoomPointerLock {
    static weak var owner: (any LoomPointerLockHost)?
    let id: UInt64
    weak var element: Element?
    let target: UInt64
    weak var window: LoomHostWindow?
    let point: CGPoint
    var monitors: [LoomEventMonitor] = []
    var stopFrames: (() -> Void)?
    private let capture: LoomPointerCapture
    private var captured = true

    init(element: Element?, target: UInt64 = 0, point: CGPoint, window: LoomHostWindow, capture: LoomPointerCapture, page: UInt64 = 0) {
        self.element = element
        self.target = target
        self.point = point
        self.window = window
        self.capture = capture
        capture.lock()
        id = LoomPointerLockBridge.begin(page: page, window: 0, at: point, time: 0, scale: 1, system: false, locked: true)?.id ?? 0
    }

    func end() -> [Value]? {
        guard captured else { return nil }
        captured = false
        let look = id == 0 ? nil : LoomPointerLockBridge.release(id: id, external: (0, 0, true)).look
        Self.release(monitors, stopFrames, capture)
        monitors = []
        stopFrames = nil
        return look
    }

    func finish() {
        guard captured else { return }
        captured = false
        Self.release(monitors, stopFrames, capture)
        monitors = []
        stopFrames = nil
    }

    private static func release(_ monitors: [LoomEventMonitor], _ stopFrames: (() -> Void)?, _ capture: LoomPointerCapture) {
        monitors.forEach { $0.cancel() }
        stopFrames?()
        capture.unlock()
    }

    deinit {
        guard captured else { return }
        if Thread.isMainThread { _ = end(); return }
        DispatchQueue.main.async { [id, monitors, stopFrames, capture] in
            if id != 0 { _ = LoomPointerLockBridge.release(id: id, external: (0, 0, true)) }
            Self.release(monitors, stopFrames, capture)
        }
    }
}

protocol LoomPointerLockHost: LoomPageView {
    var pointerLockState: LoomPointerLock? { get set }
    var captureHintPill: LoomCaptureHintPill? { get set }
    var pointerLockContent: LoomPlatformLayer { get }
    var playbackActive: Bool { get }
    var hearsLookScrolls: Bool { get }
    var hearsLookPinches: Bool { get }
    func pointerLockTarget(at p: CGPoint) -> (element: Element?, target: UInt64)?
    func isValidLookTarget(_ lock: LoomPointerLock) -> Bool
    func canDeliverLookRelease(_ lock: LoomPointerLock) -> Bool
    func deliverLook(_ lock: LoomPointerLock, _ arguments: [Value])
    func hasScrollGesture(at p: CGPoint) -> Bool
    func hasSwipeGesture(at p: CGPoint) -> Bool
    func hasPinchGesture(_ kind: LoomEventKind, at p: CGPoint) -> Bool
    func deliverCapturedScroll(_ event: LoomInputEvent, at p: CGPoint)
    func deliverCapturedSwipe(_ event: LoomInputEvent, at p: CGPoint)
    func deliverCapturedMagnify(_ event: LoomInputEvent, at p: CGPoint)
    func deliverCapturedRotate(_ event: LoomInputEvent, at p: CGPoint)
}

extension LoomPointerLockHost {
    func lockShowInputCaptureHint() {
        guard LoomCaptureHintPlan.canShow(text: inputCaptureHint, width: bounds.width), let text = inputCaptureHint, window != nil, let root = layer else { return }
        let pill = captureHintPill ?? LoomCaptureHintPill()
        captureHintPill = pill
        let ink = theme.color(nil, default: "background"), fill = theme.color(nil, default: "text")
        let caption = LoomCoreTextBackend.Label(text, font: LoomFont.systemFont(ofSize: 12, weight: .medium), color: ink)
        let plan = LoomCaptureHintPlan(text: caption.size, width: bounds.width, top: max(0, visibleRect.minY))
        pill.show(text, ink: ink, frame: plan.frame, label: plan.label, in: root, placedIn: pointerLockContent,
                  scale: window?.backingScaleFactor ?? 2, fill: fill.copy(alpha: 0.86) ?? fill) { context in
            _ = LoomHostInk.drawing(in: context, flipped: false) { caption.draw(at: .zero) }
        }
    }

    func pointerLockMouseDown(_ event: LoomInputEvent, at p: CGPoint) {
        guard runtime.trust == .app || !LoomDeveloperInput.matches(event) else { return }
        guard let window,
              LoomPointerLockBridge.canBegin(
                lookHandlers: runtime.lookHandlers,
                alreadyLocked: pointerLockState != nil,
                kind: event.eventKind,
                screenHint: inputCaptureHint,
                fallbackHint: nil,
                hasDisallowedModifier: !event.eventModifiers.isDisjoint(with: [.control, .command, .option]),
                sameWindow: LoomView.eventWindow(event) === window,
                isKeyWindow: window.isKeyWindow,
                appActive: LoomPlatformView.appIsActive(),
                hasModal: LoomPlatformView.input.hasModal(over: window),
                playbackActive: playbackActive,
                visible: !isHiddenOrHasHiddenAncestor,
                containsPoint: visibleRect.contains(p)
              ),
              let found = pointerLockTarget(at: p) else { return }
        if window.firstResponder !== self, acceptsFocus { window.makeFirstResponder(self) }
        guard window.firstResponder === self else { return }
        beginPointerLock(found.element, target: found.target, at: p, in: window)
    }

    private func beginPointerLock(_ element: Element?, target: UInt64, at p: CGPoint, in window: LoomHostWindow) {
        LoomPointerLock.owner?.releasePointerLock()
        let lock = LoomPointerLock(element: element, target: target, point: p, window: window, capture: LoomView.pointerCapture, page: runtime.handle?.id ?? 0)
        pointerLockState = lock
        LoomPointerLock.owner = self
        lock.monitors = [LoomPlatformView.input.capturePointer(in: window) { [weak self] in self?.releasePointerLock() },
                         LoomPlatformView.input.monitor([.keyDown, .primaryDown, .secondaryDown]) { [weak self] event in
                             self?.pointerLockMonitor(event)
                             return false
                         }]
        lock.stopFrames = loomFrames(maxFps: 0) { [weak self] _ in self?.lockFlushPointerLook() }
        deliverLook(lock, [.double(0), .double(0), .bool(true)])
        showInputCaptureHint()
    }

    func lockReleasePointerLock() {
        guard let lock = pointerLockState else { return }
        pointerLockState = nil
        if LoomPointerLock.owner === self { LoomPointerLock.owner = nil }
        let look = lock.end()
        if canDeliverLookRelease(lock), let look {
            deliverLook(lock, look)
        }
    }

    func pointerLockMonitor(_ event: LoomInputEvent) {
        guard pointerLockState != nil else { return }
        if LoomPointerLockBridge.shouldReleaseOnMonitor(
            kind: event.eventKind,
            keyCode: event.eventKind == .keyDown ? event.keyCode : 0,
            hasCommand: event.eventModifiers.contains(.command),
            hasControl: event.eventModifiers.contains(.control),
            sameWindow: LoomView.eventWindow(event) === window
        ) {
            releasePointerLock()
        }
    }

    func hasValidPointerLock() -> Bool {
        guard let lock = pointerLockState, isValidLookTarget(lock),
              let window, window === lock.window, window.isKeyWindow, window.firstResponder === self,
              playbackActive, !isHiddenOrHasHiddenAncestor, visibleRect.contains(lock.point) else { return false }
        return true
    }

    func lockRouteCapturedPointer(_ event: LoomInputEvent) -> Bool {
        guard let lock = pointerLockState else { return false }
        switch LoomPointerLockBridge.capturedPointerAction(kind: event.eventKind, hasValidTarget: hasValidPointerLock()) {
        case 2:
            _ = LoomPointerLockBridge.route(id: lock.id, window: 0, phase: 0, secondary: false, hasControl: false, sameWindow: true, at: .zero, external: (Double(event.deltaX), Double(event.deltaY), true))
            return true
        case 1:
            releasePointerLock()
            return false
        case 3:
            deliverCapturedGesture(event)
            return true
        default:
            return false
        }
    }

    func lockFlushPointerLook() {
        guard let lock = pointerLockState else { return }
        let valid = hasValidPointerLock()
        let out = LoomPointerLockBridge.frame(id: lock.id, window: 0, scale: 1, valid: valid, external: (0, 0, true))
        if out.ended {
            pointerLockState = nil
            if LoomPointerLock.owner === self { LoomPointerLock.owner = nil }
            lock.finish()
            if canDeliverLookRelease(lock), let look = out.look { deliverLook(lock, look) }
            return
        }
        if valid, let look = out.look { deliverLook(lock, look) }
    }

    func lockCapturesGesture(_ event: LoomInputEvent) -> Bool {
        if pointerLockState != nil { return true }
        return capturesGesture(event.eventKind, at: convert(event.locationInWindow, from: nil))
    }

    func capturesGesture(_ type: LoomEventKind, at p: CGPoint) -> Bool {
        guard visibleRect.contains(p) else { return false }
        return LoomPointerLockBridge.gestureCaptureAction(
            kind: type,
            containsPoint: true,
            hasScrollHandlers: hearsLookScrolls,
            hasScrollAtPoint: hasScrollGesture(at: p),
            hasSwipeAtPoint: hasSwipeGesture(at: p),
            hasPinchHandlers: hearsLookPinches,
            hasMagnifyAtPoint: type == .magnify && hasPinchGesture(.magnify, at: p),
            hasRotateAtPoint: type == .rotate && hasPinchGesture(.rotate, at: p)
        ) != 0
    }

    func lockDeliverCapturedGesture(_ event: LoomInputEvent) {
        let point = pointerLockState?.point ?? convert(event.locationInWindow, from: nil)
        switch LoomPointerLockBridge.gestureCaptureAction(
            kind: event.eventKind,
            containsPoint: true,
            hasScrollHandlers: hearsLookScrolls,
            hasScrollAtPoint: true,
            hasSwipeAtPoint: true,
            hasPinchHandlers: true,
            hasMagnifyAtPoint: true,
            hasRotateAtPoint: true
        ) {
        case 1: deliverCapturedScroll(event, at: point)
        case 2: deliverCapturedSwipe(event, at: point)
        case 3: deliverCapturedMagnify(event, at: point)
        case 4: deliverCapturedRotate(event, at: point)
        default: break
        }
    }
    func pageLookTarget(at p: CGPoint) -> (element: Element?, target: UInt64)? {
        guard var reply = runtime.handle?.observe([.string("lookTarget"), .double(p.x), .double(p.y)]),
              let target = reply.integer(8), target != 0 else { return nil }
        return (nil, target)
    }

    func pageLookStatus(_ lock: LoomPointerLock) -> UInt8 {
        guard lock.target != 0,
              var reply = runtime.handle?.observe([.string("lookState"), .int(Int(truncatingIfNeeded: lock.target))]),
              let status = reply.byte() else { return 0 }
        return status
    }

    func deliverPageLook(_ lock: LoomPointerLock, _ arguments: [Value]) {
        guard lock.target != 0, arguments.count == 3,
              let dx = arguments[0].asDouble, let dy = arguments[1].asDouble, case let .bool(locked) = arguments[2] else { return }
        _ = runtime.accept([.string("look"), .int(Int(truncatingIfNeeded: lock.target)), .double(dx), .double(dy), .bool(locked)])
        updateNow()
    }
}

extension LoomView: LoomPointerLockHost {
    @_spi(LoomTools) public static var pointerCapture = LoomPointerCapture.system
    @_spi(LoomTools) public static var eventWindow: (LoomInputEvent) -> LoomHostWindow? = { $0.eventWindow }

    public var pointerLocked: Bool { pointerLockState != nil }

    public static func releaseActivePointerLock() {
        LoomPointerLock.owner?.releasePointerLock()
    }

    public func showInputCaptureHint() { lockShowInputCaptureHint() }
    public var inputCaptureHintShown: Bool { captureHintPill?.isShown == true }
    public func hideInputCaptureHint() { captureHintPill?.hide() }
    public func releasePointerLock() { lockReleasePointerLock() }
    public func routeCapturedPointer(_ event: LoomInputEvent) -> Bool { lockRouteCapturedPointer(event) }
    @_spi(LoomTools) public func flushPointerLook() { lockFlushPointerLook() }
    public func capturesGesture(_ event: LoomInputEvent) -> Bool { lockCapturesGesture(event) }
    public func deliverCapturedGesture(_ event: LoomInputEvent) { lockDeliverCapturedGesture(event) }

    var pointerLockContent: LoomPlatformLayer { content }
    var hearsLookScrolls: Bool { hearsScrolls }
    var hearsLookPinches: Bool { hearsPinches }

    func pointerLockTarget(at p: CGPoint) -> (element: Element?, target: UInt64)? {
        if rustPage?.isLive == true { return pageLookTarget(at: p) }
        return lookTarget(at: p).map { ($0, 0) }
    }

    func isValidLookTarget(_ lock: LoomPointerLock) -> Bool {
        if lock.target != 0 { return pageLookStatus(lock) == 2 }
        guard let e = lock.element else { return false }
        return e.style.onLook != nil && !e.style.disabled && !e.style.hidden && isAttached(e)
    }

    func canDeliverLookRelease(_ lock: LoomPointerLock) -> Bool {
        if lock.target != 0 { return pageLookStatus(lock) >= 1 }
        guard let e = lock.element else { return false }
        return e.style.onLook != nil && isAttached(e)
    }

    func deliverLook(_ lock: LoomPointerLock, _ arguments: [Value]) {
        renderer.tracking = true
        defer { renderer.tracking = false }
        if lock.target != 0 { return deliverPageLook(lock, arguments) }
        guard let e = lock.element, let action = e.style.onLook else { return }
        runtime.perform(action: action, on: e, arguments: arguments)
        updateNow()
    }

    func hasScrollGesture(at p: CGPoint) -> Bool { scrollHandler(at: p) != nil }
    func hasSwipeGesture(at p: CGPoint) -> Bool { swipeTarget(at: p) != nil }
    func hasPinchGesture(_ kind: LoomEventKind, at p: CGPoint) -> Bool { pinchTarget(kind, at: p) != nil }

    func deliverCapturedScroll(_ event: LoomInputEvent, at p: CGPoint) {
        if !gestureScroll(event, at: p) { _ = swipeScrollWheel(event, at: p) }
    }

    func deliverCapturedSwipe(_ event: LoomInputEvent, at p: CGPoint) {
        _ = swipeScrollWheel(event, at: p)
    }

    func deliverCapturedMagnify(_ event: LoomInputEvent, at p: CGPoint) {
        _ = gestureMagnify(event, at: p)
    }

    func deliverCapturedRotate(_ event: LoomInputEvent, at p: CGPoint) {
        _ = gestureRotate(event, at: p)
    }
}

extension LoomMacPageView: LoomPointerLockHost {
    package var pointerLocked: Bool { pointerLockState != nil }
    package func showInputCaptureHint() { lockShowInputCaptureHint() }
    package var inputCaptureHintShown: Bool { captureHintPill?.isShown == true }
    package func hideInputCaptureHint() { captureHintPill?.hide() }
    package func releasePointerLock() { lockReleasePointerLock() }
    package func routeCapturedPointer(_ event: LoomInputEvent) -> Bool { lockRouteCapturedPointer(event) }
    package func flushPointerLook() { lockFlushPointerLook() }
    package func capturesGesture(_ event: LoomInputEvent) -> Bool { lockCapturesGesture(event) }
    package func deliverCapturedGesture(_ event: LoomInputEvent) { lockDeliverCapturedGesture(event) }

    var pointerLockContent: LoomPlatformLayer { content }
    var hearsLookScrolls: Bool { session.scrollHandlers }
    var hearsLookPinches: Bool { session.pinchHandlers }

    func pointerLockTarget(at p: CGPoint) -> (element: Element?, target: UInt64)? {
        page?.closed == false ? pageLookTarget(at: p) : nil
    }

    func isValidLookTarget(_ lock: LoomPointerLock) -> Bool { page?.closed == false && pageLookStatus(lock) == 2 }
    func canDeliverLookRelease(_ lock: LoomPointerLock) -> Bool { page?.closed == false && pageLookStatus(lock) >= 1 }

    func deliverLook(_ lock: LoomPointerLock, _ arguments: [Value]) {
        guard page?.closed == false else { return }
        deliverPageLook(lock, arguments)
    }

    func hasScrollGesture(at p: CGPoint) -> Bool {
        session.handle?.observe([.string("wheelHandler"), .double(p.x), .double(p.y), .null, .double(0)]) != nil
    }

    func hasSwipeGesture(at p: CGPoint) -> Bool {
        session.handle?.observe([.string("swipeHandler"), .double(p.x), .double(p.y), .null, .double(0)]) != nil
    }

    func hasPinchGesture(_ kind: LoomEventKind, at p: CGPoint) -> Bool {
        session.handle?.observe([.string("pinchHandler"), .double(p.x), .double(p.y), .bool(kind == .rotate), .null, .double(0)]) != nil
    }

    private func sendCapturedWheel(_ event: LoomInputEvent, at p: CGPoint) {
        pointer(3, at: p, window: p, flags: UInt(event.eventModifiers.rawValue), [
            .double(event.scrollingDeltaX), .double(event.scrollingDeltaY),
            .int(Int(event.eventPhase.rawValue)), .int(Int(event.eventMomentum.rawValue)),
            .bool(event.hasPreciseScrollingDeltas), .int(Int(event.eventModifiers.rawValue)),
            .bool(event.isDirectionInvertedFromDevice)
        ])
    }

    func deliverCapturedScroll(_ event: LoomInputEvent, at p: CGPoint) {
        guard hasScrollGesture(at: p) || hasSwipeGesture(at: p) else { return }
        sendCapturedWheel(event, at: p)
    }

    func deliverCapturedSwipe(_ event: LoomInputEvent, at p: CGPoint) {
        guard hasSwipeGesture(at: p) else { return }
        sendCapturedWheel(event, at: p)
    }

    func deliverCapturedMagnify(_ event: LoomInputEvent, at p: CGPoint) {
        pointer(16, at: p, window: p, flags: UInt(event.eventModifiers.rawValue),
                [.bool(false), .int(Int(event.eventPhase.rawValue)), .double(event.magnification)])
    }

    func deliverCapturedRotate(_ event: LoomInputEvent, at p: CGPoint) {
        pointer(16, at: p, window: p, flags: UInt(event.eventModifiers.rawValue),
                [.bool(true), .int(Int(event.eventPhase.rawValue)), .double(Double(event.rotation))])
    }
}
