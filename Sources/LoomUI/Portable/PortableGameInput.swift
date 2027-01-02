#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation

public extension LoomView {
    var pointerLocked: Bool { surface.holdsPointer }
    var inputCaptureHintShown: Bool { surface.showsInputCaptureHint }
    func hideInputCaptureHint() { surface.hideInputCaptureHint() }

    func routeCapturedPointer(_ event: LoomInputEvent) -> Bool {
        guard pointerLocked else { return false }
        return [2, 3].contains(LoomPointerLockBridge.capturedPointerAction(kind: event.eventKind, hasValidTarget: true))
    }

    func capturesGesture(_ event: LoomInputEvent) -> Bool { pointerLocked }

    func deliverCapturedGesture(_ event: LoomInputEvent) {}

    func routeGameKey(_ event: LoomInputEvent, down: Bool) {
        if down, LoomPointerLockBridge.shouldReleaseOnMonitor(kind: .keyDown, keyCode: event.keyCode, hasCommand: false, hasControl: false, sameWindow: true) { releasePointerLock() }
        if pluginTakesKey(event, down: down) { return }
        let name = LoomPlugins.keyName(event)
        if surface.takesGameKey(name, down: down, isRepeat: event.isARepeat) { return }
        if down {
            _ = handle("key", [.string(name), LoomView.keyModifiers(event.eventModifiers), .bool(event.isARepeat)])
        } else {
            _ = handle("keyUp", [.string(name)])
        }
    }
}
#endif
