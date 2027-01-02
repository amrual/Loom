import CLoomBridge
import Foundation
import LoomCore
import LoomGeometry

extension LoomTextEditor {
    var textOriginY: CGFloat { textInset.height - scrollOffset }

    public var maximumScrollOffset: CGFloat {
        guard scrollsWithinBounds, let viewport else { return 0 }
        return max(0, contentSize.height - viewport.height)
    }

    public func scroll(to offset: CGFloat) { scroll(.scroll, value: offset) }

    public func revealCaret() {
        guard viewport != nil else { return }
        let rect = caretRect(at: head)
        if revealHandler?(rect) == true { return }
        if scrollsWithinBounds { scroll(.reveal, value: rect.minY, bottom: rect.maxY) }
        else { revealInEnclosingView(rect) }
    }

    func handleScrollWheel(_ event: LoomInputEvent) -> Bool {
        scroll(.wheel, value: event.scrollingDeltaY, event: event)
    }

    @discardableResult
    func scroll(_ action: LoomEditorScrollAction, value: CGFloat = 0, bottom: CGFloat = 0, event: LoomInputEvent? = nil) -> Bool {
        guard scrollsWithinBounds || action == .reset || action == .stop else { return false }
        var input = LoomEditorViewport()
        input.action = action
        if action != .tick && action != .stop && action != .reset, let viewport {
            input.content = contentSize.height
            input.height = viewport.height
        }
        input.value = value
        input.bottom = bottom
        if let event {
            input.phase = UInt64(event.eventPhase.rawValue)
            input.momentum = UInt64(event.eventMomentum.rawValue)
            input.unit = input.phase != 0 || input.momentum != 0 || event.hasPreciseScrollingDeltas ? 1 : lines.typedHeight
            input.duration = scrollBounceDuration
        }
        if action == .tick || event != nil { input.time = ProcessInfo.processInfo.systemUptime }
        let step = loom_editor_wheel(lines.session, input)
        if step.stop || step.recovery.isFinite {
            bounceTimer?.invalidate()
            bounceTimer = nil
        }
        if step.handled && step.recovery.isFinite {
            bounceTimer = startTimer(interval: 1.0 / 60) { $0.scroll(.tick) }
        }
        if action == .reset {
            scrollOffset = step.offset
            refresh()
        } else if step.offset != scrollOffset {
            scrollOffset = step.offset
            reportAttachmentFrames()
            refresh()
            onScrollOffsetChange?(step.offset)
        }
        return step.handled
    }
}
