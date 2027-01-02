import Foundation

package struct LoomDragGesture {
    package var active = false
}

package extension LoomGestureHost {
    var pressSlop: CGFloat { dragThreshold }

    func yields(_ e: Element, at p: CGPoint, scrollOnly: Bool = false) -> Bool {
        e.style.yieldsToControls && controlAbove(e, at: p, scrollOnly: scrollOnly)
    }

    func controlAbove(_ e: Element, at p: CGPoint, scrollOnly: Bool) -> Bool {
        e.isBelowControl(scrollOnly: scrollOnly, isInteractive: { self.isInteractive($0) }, hit: { self.hit(self.runtime.root, p, $0)?.0 })
    }

    func gestureMagnify(at p: CGPoint, phase: LoomEventPhase, magnification: CGFloat) -> Bool { gesturePinch(.magnify, at: p, phase: phase, amount: magnification) }

    func gestureRotate(at p: CGPoint, phase: LoomEventPhase, degrees: CGFloat) -> Bool { gesturePinch(.rotate, at: p, phase: phase, amount: degrees) }

    func lookTarget(at p: CGPoint) -> Element? {
        guard runtime.lookHandlers, let e = hit(runtime.root, p, { $0.style.onLook != nil && !$0.style.disabled })?.0, !controlAbove(e, at: p, scrollOnly: false) else { return nil }
        return e
    }

    func pinchTarget(_ kind: LoomEventKind, at p: CGPoint) -> Element? {
        guard let found = hit(runtime.root, p, { LoomPinchRule.action(kind, on: $0) != nil && !$0.style.disabled })?.0, !yields(found, at: p) else { return nil }
        return found
    }

    func gesturePinch(_ kind: LoomEventKind, at p: CGPoint, phase: LoomEventPhase, amount: CGFloat) -> Bool {
        guard runtime.pinchHandlers else { return false }
        let ended = phase == .ended || phase == .cancelled
        if phase == .began || (phase.isEmpty && !gestures.isPinchResolved(for: kind)) {
            let resolved = activePointerTarget { LoomPinchRule.action(kind, on: $0) != nil } ?? pinchTarget(kind, at: p)
            gestures.setPinch(kind, target: resolved, resolved: true)
        }
        let target = gestures.pinchTarget(for: kind)
        if ended { gestures.setPinch(kind, target: nil, resolved: false) }
        guard let e = target, let action = LoomPinchRule.action(kind, on: e), let raw = pointInElement(p, of: e) else { return false }
        tracksPointer = true
        let local = CGPoint(x: logicalX(raw.x, in: e), y: raw.y)
        runtime.perform(action: action, on: e, arguments: [.double(Double(amount)), .bool(ended), .double(Double(local.x)), .double(Double(local.y)), .bool(phase == .cancelled)])
        updateNow()
        tracksPointer = false
        return true
    }

    func logicalX(_ x: CGFloat, in e: Element) -> CGFloat {
        e.rightToLeft && !isMirrored(e) ? e.frame.width - x : x
    }

    func scrollHandler(at p: CGPoint) -> Element? {
        guard let e = hit(runtime.root, p, { $0.style.onScroll != nil && !$0.style.disabled })?.0, !yields(e, at: p, scrollOnly: true) else { return nil }
        return e
    }
}
