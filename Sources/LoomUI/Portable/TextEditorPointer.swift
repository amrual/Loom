import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

enum LoomDragScroll {
    static var timer: Timer? { didSet { oldValue?.invalidate() } }
    private static let release = LoomPlatformView.input.monitor([.primaryDown, .primaryUp, .moved]) { _ in
        timer = nil
        return false
    }

    static func past(_ y: CGFloat, top: CGFloat, bottom: CGFloat) -> CGFloat {
        !y.isFinite ? 0 : y < min(top, bottom) ? y - min(top, bottom) : max(0, y - max(top, bottom))
    }

    static func keep(_ step: @escaping () -> Void) {
        _ = release
        let next = Timer(fire: Date(timeIntervalSinceNow: 0.05), interval: 0, repeats: false) { _ in step() }
        RunLoop.main.add(next, forMode: .common)
        timer = next
    }
}

extension LoomTextEditor {
    func press(_ event: LoomInputEvent, at point: CGPoint) -> Bool {
        guard viewport != nil else { return false }
        var touch = LoomEditorTouch()
        switch event.eventKind {
        case .primaryDown:
            takeFocus()
            if composition != nil, inputMethodTakes(event) { return true }
            unmark()
            touch.phase = .down
            touch.clicks = event.clickCount
            touch.shift = event.eventModifiers.contains(.shift)
            touch.inside = !isSecret && pointInSelection(point)
        case .primaryDragged:
            touch.phase = .drag
            if pendingDrag == nil {
                let outside = !isVisible(point)
                scrollEnclosingView(toward: event)
                scroll(.drag, value: point.y)
                LoomDragScroll.timer = nil
                if outside { LoomDragScroll.keep { [weak self] in self.map { _ = $0.press(event, at: $0.location(of: event)) } } }
            }
        case .primaryUp:
            if composition != nil { _ = inputMethodTakes(event) }
            LoomDragScroll.timer = nil
            touch.phase = .up
        default: return false
        }
        if touch.phase == .down || touch.phase == .drag && pendingDrag == nil { touch.given = hit(point) }
        touch.anchor = anchor
        touch.head = head
        let effect = loom_editor_hit(lines.session, point.x, point.y, touch)
        let range = NSRange(location: effect.start, length: effect.length)
        let pressed = pendingDrag
        pendingDrag = effect.pending ? pressed ?? event : nil
        if effect.drag, let pressed { beginTextDrag(range: range, event: pressed) }
        if effect.pose.anchor != NSNotFound {
            positions.pose = effect.pose
            positions.selection = effect.selection
            finishSelection(from: range, user: true)
        }
        return true
    }

    func setFocused(_ value: Bool) {
        let changed = focused != value
        focused = value
        if changed { onFocusChange?(value) }
        restartBlink()
        refreshSelection()
    }
}
