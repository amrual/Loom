import CLoomBridge
import LoomBridge
import Foundation

package struct LoomPagingState {
    package enum Step: Equatable {
        case none
        case begin(Double)
        case track(Double)
        case cancel
        case release(velocity: Double, target: Int)
    }

    package static let settleDuration: Double = 0.4
    private var object: LoomBridgeObject?
    package private(set) var isPaging = false

    package init() {}
    package mutating func reset() { self = Self() }

    package mutating func handle(_ event: LoomInputEvent, inverted: Bool, pager: Element? = nil,
                                 frame initialFrame: LoomPagingFrame = LoomPagingFrame(), phase eventPhase: LoomEventPhase? = nil,
                                 canBegin: (CGFloat) -> Bool) -> (consumed: Bool, step: Step) {
        let phase = eventPhase ?? event.eventPhase, momentum = event.eventMomentum
        let dx = event.scrollingDeltaX, dy = event.scrollingDeltaY, time = event.timestamp
        func apply(_ answer: UInt8) -> LoomPagingStep {
            var frame = initialFrame
            if let pager {
                if answer == 1 { frame.selected = Int64(pager.selectedPage) }
                else if phase.contains(.ended), isPaging {
                    frame.selected = Int64(pager.selectedPage)
                    frame.count = Int64(pager.pageCount)
                    frame.offset = pager.pagerOffset
                    frame.width = pager.pageWidth
                    frame.disabled = pager.style.disabled
                    frame.rtl = pager.rightToLeft
                }
            }
            let copy = !isKnownUniquelyReferenced(&object)
            let reply = withExtendedLifetime(object) { loom_paging_handle(object?.id ?? 0, copy, UInt64(phase.rawValue), UInt64(momentum.rawValue), dx, dy, time, inverted, answer, frame) }
            if reply.state.id != 0 { object = try? LoomBridgeObject(reply.state) }
            return reply
        }
        var reply = apply(0)
        if reply.kind == 5 { reply = apply(canBegin(reply.delta) ? 1 : 2) }
        isPaging = reply.active
        let step: Step = switch reply.kind {
        case 1: .begin(reply.delta)
        case 2: .track(reply.delta)
        case 3: .cancel
        case 4: .release(velocity: reply.delta, target: Int(reply.target))
        default: .none
        }
        return (reply.consumed, step)
    }

    package static func travel(_ offset: Double, adding delta: Double, selected: Int, count: Int, width: Double) -> (offset: Double, neighbor: Int) {
        let moved = min(max(offset + delta, selected == (count > .min ? count - 1 : .min) ? 0 : -width), selected == 0 ? 0 : width)
        let next = moved > 0 ? (selected > .min ? selected - 1 : -1) : moved < 0 && selected < .max ? selected + 1 : -1
        return (moved, next >= 0 && next < count ? next : -1)
    }
}
