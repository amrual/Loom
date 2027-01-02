import Foundation
import LoomCore

final class LoomPointerLock {
    static weak var owner: LoomMacPageView?
    let id: UInt64
    weak var window: LoomHostWindow?
    var monitors: [LoomEventMonitor] = []
    var stopFrames: (() -> Void)?
    private var capture: LoomPointerCapture?

    init(id: UInt64, window: LoomHostWindow, capture: LoomPointerCapture) {
        self.id = id
        self.window = window
        self.capture = capture
        capture.lock()
    }

    func finish() {
        guard let capture else { return }
        self.capture = nil
        Self.release(monitors, stopFrames, capture)
    }

    private static func release(_ monitors: [LoomEventMonitor], _ stopFrames: (() -> Void)?, _ capture: LoomPointerCapture) {
        monitors.forEach { $0.cancel() }
        stopFrames?()
        capture.unlock()
    }

    deinit {
        guard let capture else { return }
        let release = { [id, monitors, stopFrames] in
            _ = LoomPointerLockBridge.release(id: id)
            Self.release(monitors, stopFrames, capture)
        }
        if Thread.isMainThread { release() } else { DispatchQueue.main.async(execute: release) }
    }
}

extension LoomPlatformView {
    @_spi(LoomTools) public static var pointerCapture = LoomPointerCapture.system
    @_spi(LoomTools) public static var eventWindow: (LoomInputEvent) -> LoomHostWindow? = { $0.eventWindow }

    public static func releaseActivePointerLock() {
        LoomPointerLock.owner?.releasePointerLock()
    }
}

extension LoomMacPageView {
    package var pointerLocked: Bool { pointerLockState != nil }
    package var inputCaptureHintShown: Bool { captureHintPill?.isShown == true }
    package func hideInputCaptureHint() { captureHintPill?.hide() }

    package func showInputCaptureHint() {
        guard LoomCaptureHintPlan.canShow(text: inputCaptureHint, width: bounds.width), let text = inputCaptureHint, window != nil, let root = layer else { return }
        let pill = captureHintPill ?? LoomCaptureHintPill()
        captureHintPill = pill
        let ink = theme.color(nil, default: "background"), fill = theme.color(nil, default: "text")
        let caption = LoomCoreTextBackend.Label(text, font: LoomFont.systemFont(ofSize: 12, weight: .medium), color: ink)
        let plan = LoomCaptureHintPlan(text: caption.size, width: bounds.width, top: max(0, visibleRect.minY))
        pill.show(text, ink: ink, frame: plan.frame, label: plan.label, in: root, placedIn: content,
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
                sameWindow: LoomPlatformView.eventWindow(event) === window,
                isKeyWindow: window.isKeyWindow,
                appActive: LoomPlatformView.appIsActive(),
                hasModal: LoomPlatformView.input.hasModal(over: window),
                playbackActive: playbackActive,
                visible: !isHiddenOrHasHiddenAncestor,
                containsPoint: visibleRect.contains(p)
              ),
              isLive, let handle = session.handle,
              var reply = handle.observe([.string("lookTarget"), .double(p.x), .double(p.y)]),
              let target = reply.integer(8), target != 0 else { return }
        if window.firstResponder !== self, acceptsFocus { window.makeFirstResponder(self) }
        guard window.firstResponder === self else { return }
        LoomPointerLock.owner?.releasePointerLock()
        guard isLive, session.handle === handle,
              let started = LoomPointerLockBridge.begin(page: handle.id, window: 0, at: p, time: 0, scale: 1, system: false, locked: true, target: target) else { return }
        let lock = LoomPointerLock(id: started.id, window: window, capture: LoomPlatformView.pointerCapture)
        pointerLockState = lock
        LoomPointerLock.owner = self
        lock.monitors = [LoomPlatformView.input.capturePointer(in: window) { [weak self] in self?.releasePointerLock() },
                         LoomPlatformView.input.monitor([.keyDown, .primaryDown, .secondaryDown]) { [weak self] event in
                             self?.pointerLockMonitor(event)
                             return false
                         }]
        lock.stopFrames = loomFrames(maxFps: 0) { [weak self] _ in self?.lockFlushPointerLook() }
        _ = session.accept([.string("look"), .int(Int(truncatingIfNeeded: target))] + started.look)
        updateNow()
        showInputCaptureHint()
    }

    func pointerLockMonitor(_ event: LoomInputEvent) {
        guard pointerLockState != nil else { return }
        if LoomPointerLockBridge.shouldReleaseOnMonitor(
            kind: event.eventKind,
            keyCode: event.eventKind == .keyDown ? event.keyCode : 0,
            hasCommand: event.eventModifiers.contains(.command),
            hasControl: event.eventModifiers.contains(.control),
            sameWindow: LoomPlatformView.eventWindow(event) === window
        ) {
            releasePointerLock()
        }
    }

    package func releasePointerLock() { _ = captured(nil, releasing: true) }
    func lockFlushPointerLook() { _ = captured(nil) }
    package func routeCapturedPointer(_ event: LoomInputEvent) -> Bool { captured(event) }

    private func captured(_ event: LoomInputEvent?, releasing: Bool = false) -> Bool {
        guard let lock = pointerLockState else { return false }
        let visible = !releasing && window === lock.window && window?.isKeyWindow == true && window?.firstResponder === self && playbackActive && !isHiddenOrHasHiddenAncestor
        let area = visibleRect
        let kind = event.map { Value.int(LoomPointerLockBridge.kindCode($0.eventKind)) } ?? .null
        let delta: (CGFloat, CGFloat)
        switch event?.eventKind {
        case .moved, .primaryDragged, .secondaryDragged, .otherDragged: delta = (event?.deltaX ?? 0, event?.deltaY ?? 0)
        default: delta = (0, 0)
        }
        guard isLive, var reply = session.handle?.observe([
            .string("lookState"), .int(Int(truncatingIfNeeded: lock.id)), kind,
            .double(delta.0), .double(delta.1),
            .bool(visible), .double(area.minX), .double(area.minY), .double(area.width), .double(area.height)
        ]), let action = reply.byte() else {
            pointerLockState = nil
            if LoomPointerLock.owner === self { LoomPointerLock.owner = nil }
            return false
        }
        if action == 1 {
            pointerLockState = nil
            if LoomPointerLock.owner === self { LoomPointerLock.owner = nil }
            lock.finish()
        }
        if action >= 3, let event {
            deliver(event, action: action, reply: &reply)
        } else if let target = reply.integer(8), let look = LoomPointerLockBridge.readLook(&reply) {
            _ = session.accept([.string("look"), .int(Int(truncatingIfNeeded: target))] + look)
            updateNow()
        }
        return action >= 2
    }

    package func capturesGesture(_ event: LoomInputEvent) -> Bool {
        pointerLocked || capturesGesture(event.eventKind, at: convert(event.locationInWindow, from: nil))
    }

    func capturesGesture(_ type: LoomEventKind, at p: CGPoint) -> Bool {
        guard visibleRect.contains(p), var reply = session.handle?.observe([
            .string("lookTarget"), .double(p.x), .double(p.y), .int(LoomPointerLockBridge.kindCode(type)), .bool(false)
        ]) else { return false }
        return reply.byte().map { $0 != 6 } ?? false
    }

    package func deliverCapturedGesture(_ event: LoomInputEvent) {
        if pointerLocked { _ = captured(event); return }
        let p = convert(event.locationInWindow, from: nil)
        guard var reply = session.handle?.observe([
            .string("lookTarget"), .double(p.x), .double(p.y), .int(LoomPointerLockBridge.kindCode(event.eventKind)), .bool(true)
        ]), let action = reply.byte() else { return }
        deliver(event, action: action, reply: &reply)
    }

    private func deliver(_ event: LoomInputEvent, action: UInt8, reply: inout LoomRustReader) {
        guard let x = reply.double(), let y = reply.double() else { return }
        let point = CGPoint(x: x, y: y)
        let flags = UInt(event.eventModifiers.rawValue)
        let phase = Value.int(Int(event.eventPhase.rawValue))
        if action == 3 {
            pointer(3, at: point, window: point, flags: flags, [
                .double(event.scrollingDeltaX), .double(event.scrollingDeltaY), phase, .int(Int(event.eventMomentum.rawValue)),
                .bool(event.hasPreciseScrollingDeltas), .int(Int(flags)), .bool(event.isDirectionInvertedFromDevice)
            ])
        } else {
            pointer(16, at: point, window: point, flags: flags, [
                .bool(action == 5), phase, .double(action == 5 ? Double(event.rotation) : event.magnification)
            ])
        }
    }
}
