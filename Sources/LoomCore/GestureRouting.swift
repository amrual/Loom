import Foundation

public enum LoomPinchRule {
    public static func action(_ kind: LoomEventKind, on e: Element) -> Int32? {
        kind == .rotate ? e.style.onRotate : e.style.onMagnify
    }
}

public struct LoomViewSwipe {
    public static func takes(_ e: Element) -> Bool { e.style.onSwipe != nil && !e.style.disabled }

    public static func triggered(_ e: Element, dx: CGFloat) -> (action: Int32, direction: Int)? {
        guard abs(dx) > 50, !e.style.disabled, let action = e.style.onSwipe else { return nil }
        return (action, (dx > 0) != e.rightToLeft ? -1 : 1)
    }

    private weak var target: Element?
    private var deltaX: CGFloat = 0
    public init() {}
    public mutating func wheel(phase: LoomEventPhase, dx: CGFloat, dy: CGFloat, hit: () -> Element?) -> (consumed: Bool, fired: (Element, Int32, Int)?) {
        switch phase {
        case .began:
            (target, deltaX) = (nil, 0)
            guard !(abs(dy) > abs(dx)), let found = hit() else { return (false, nil) }
            target = found; return (dy == 0, nil)
        case .changed where target != nil:
            guard deltaX != 0 || !(abs(dy) > abs(dx)) else { target = nil; return (false, nil) }
            deltaX += dx; return (deltaX != 0, nil)
        case .ended where target != nil:
            let old = target, dx = deltaX; (target, deltaX) = (nil, 0)
            return (true, old.flatMap { e in Self.triggered(e, dx: dx).map { (e, $0.action, $0.direction) } })
        case .cancelled: (target, deltaX) = (nil, 0); return (false, nil)
        default: return (false, nil)
        }
    }
}

package extension LoomGestureHost {
    func activePointerTarget(_ handles: (Element) -> Bool) -> Element? {
        for candidate in [gestures.drag?.follow(in: runtime), gestures.press?.follow(in: runtime), heldElement] {
            if let e = candidate, !e.style.disabled, !isBusy(e), handles(e) { return e }
        }
        return nil
    }

    func updatePinchRouting() {
        let needed = hearsPinches && isInWindow
            && (inputPage?.monitorsPinches == true || activePointerTarget { $0.style.onMagnify != nil || $0.style.onRotate != nil } != nil || gestures.magnifyTarget != nil || gestures.rotateTarget != nil)
        if needed, gestures.pinchMonitor == nil {
            gestures.pinchMonitor = monitorPinches { [weak self] event in
                guard let self else { return false }
                defer { self.updatePinchRouting() }
                return self.gesturePinch(event.kind == .rotate ? .rotate : .magnify, at: event.location, phase: event.phase, amount: event.amount)
            }
        } else if !needed, let monitor = gestures.pinchMonitor {
            monitor.cancel()
            gestures.pinchMonitor = nil
        }
    }

    func endPinchRouting() {
        endDrag()
        updatePinchRouting()
    }
}
