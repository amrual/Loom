import CLoomBridge
import Foundation

package extension LoomRustSession {
    func ownsScroll(_ scroll: Element) -> Bool {
        guard let id = scroll.scrollInstance else { return false }
        if let page = scroll.hostedScrollPage { return handle?.id == page }
        return projectedElement(instance: id) === scroll
    }

    func scrollOrder(_ scroll: Element, from old: CGFloat, presented: CGFloat, to target: CGFloat, animated: Bool, duration: Double, timing: LoomTiming?, reduced: Bool = false, relative: Bool = false, row: LoomHeldRow? = nil, layer: Bool = false) -> LoomScrollDecision {
        guard let handle, let owner = scroll.scrollInstance, ownsScroll(scroll) else { return LoomScrollDecision() }
        var order = LoomScrollOrder()
        (order.page, order.owner, order.old, order.presented, order.target) = (handle.id, owner, old, presented, target)
        (order.viewport, order.limit, order.over) = (scroll.frame.height, scroll.maxScrollOffset, row == nil ? scroll.overscrollY : 0)
        (order.animated, order.duration, order.reduced, order.relative, order.layer) = (animated, duration, reduced, relative, layer)
        if let timing {
            let curve = LoomTimingCurve(timing)
            (order.timed, order.x1, order.y1, order.x2, order.y2) = (true, curve.x1, curve.y1, curve.x2, curve.y2)
        }
        let key = row.map { LoomRustPacket($0.key).bytes } ?? []
        order.rowOffset = Double(row?.offset ?? 0)
        return loom_scroll_decision(order, key, key.count)
    }
}

package final class LoomScrollReplies {
    package final class Entry {
        package weak var scroll: Element?
        package let ticket: LoomScrollTicket
        package var frame: LoomScrollFrame
        fileprivate var callbacks: [(Bool) -> Void] = []

        fileprivate init(_ scroll: Element, _ ticket: LoomScrollTicket, _ frame: LoomScrollFrame) {
            (self.scroll, self.ticket, self.frame) = (scroll, ticket, frame)
        }

        package func finish(_ landed: Bool) {
            let pending = callbacks
            callbacks.removeAll()
            for reply in pending { reply(landed) }
        }
    }

    package init() {}
    package private(set) var entries: [Entry] = []
    package func entry(_ element: Element) -> Entry? { entries.first { $0.scroll === element } }

    package func listen(_ element: Element, _ ticket: LoomScrollTicket, _ frame: LoomScrollFrame, _ reply: ((Bool) -> Void)?) -> Entry {
        let entry = Entry(element, ticket, frame)
        if let reply { entry.callbacks.append(reply) }
        entries.append(entry)
        return entry
    }

    package func join(_ ticket: LoomScrollTicket, _ reply: ((Bool) -> Void)?) {
        guard let reply else { return }
        guard let i = index(ticket) else { return reply(false) }
        entries[i].callbacks.append(reply)
    }

    private func index(_ ticket: LoomScrollTicket) -> Int? {
        entries.firstIndex { $0.ticket.number == ticket.number && $0.ticket.page == ticket.page }
    }

    package func take(_ ticket: LoomScrollTicket) -> Entry? {
        guard ticket.number != 0, let index = index(ticket) else { return nil }
        return entries.remove(at: index)
    }

    package func detach() -> [Entry] {
        defer { entries.removeAll() }
        return entries
    }
}
