import Foundation

package typealias LoomScrollTicket = (page: UInt64, owner: UInt64, number: UInt64)
package typealias LoomScrollDecision = (ticket: LoomScrollTicket, replaced: LoomScrollTicket, target: Double, moveBy: Double, ignore: Bool, join: Bool, accepted: Bool, bottom: Bool)
package typealias LoomScrollFrame = (offset: Double, goal: Double, displacement: Double, end: Double, delay: Double, active: Bool, landed: Bool, apply: Bool, bottom: Bool)

package extension LoomTiming {
    var points: Value { let c = LoomTimingCurve(self); return .list([.double(c.x1), .double(c.y1), .double(c.x2), .double(c.y2)]) }
}

package extension LoomRustSession {
    func ownsScroll(_ scroll: Element) -> Bool {
        guard let id = scroll.scrollInstance else { return false }
        return scroll.hostedScrollPage.map { handle?.id == $0 } ?? (projectedElement(instance: id) === scroll)
    }

    func scrollOrder(_ scroll: Element, from old: CGFloat, presented: CGFloat, to target: CGFloat, animated: Bool, duration: Double, timing: LoomTiming?, reduced: Bool = false, relative: Bool = false, row: LoomHeldRow? = nil, layer: Bool = false) -> LoomScrollDecision {
        let none: LoomScrollDecision = ((0, 0, 0), (0, 0, 0), 0, 0, false, false, false, false)
        guard let handle, let owner = scroll.scrollInstance, ownsScroll(scroll) else { return none }
        let curve = timing?.points ?? .null
        guard var reply = handle.observe([.string("scrollJump"), .int(Int(truncatingIfNeeded: owner)), .double(old), .double(presented), .double(target), .double(scroll.frame.height), .double(scroll.maxScrollOffset), .double(row == nil ? scroll.overscroll : 0), .double(duration), .bool(animated), .bool(reduced), .bool(relative), .bool(layer), curve, row.map { .list([$0.key, .double($0.offset)]) } ?? .null]),
              let number = reply.integer(8), let replaced = reply.integer(8), let aim = reply.double(), let moveBy = reply.double(), let bits = reply.byte() else { return none }
        return ((number == 0 ? 0 : handle.id, number == 0 ? 0 : owner, number), (replaced == 0 ? 0 : handle.id, replaced == 0 ? 0 : owner, replaced), aim, moveBy, bits & 2 != 0, bits & 4 != 0, bits & 1 != 0, bits & 8 != 0)
    }

    @discardableResult func scrollInstall(_ ticket: LoomScrollTicket, before: Double, placed: Double, limit: Double, scale: Double, now: Double) -> LoomScrollFrame {
        guard let handle, handle.id == ticket.page, var reply = handle.observe([.string("scrollJump"), .int(Int(truncatingIfNeeded: ticket.owner)), .int(Int(truncatingIfNeeded: ticket.number)), .double(before), .double(placed), .double(limit), .double(scale), .double(now)]),
              let offset = reply.double(), let goal = reply.double(), let displacement = reply.double(), let end = reply.double(), let delay = reply.double(), let bits = reply.byte() else { return (0, 0, 0, 0, 0, false, false, false, false) }
        return (offset, goal, displacement, end, delay, bits & 1 != 0, bits & 2 != 0, bits & 4 != 0, bits & 8 != 0)
    }

    func scrollLanded(_ ticket: LoomScrollTicket, current: Double, limit: Double) -> Bool {
        handle?.id == ticket.page && handle?.observe([.string("scrollJump"), .int(Int(truncatingIfNeeded: ticket.owner)), .int(Int(truncatingIfNeeded: ticket.number)), .double(current), .double(limit)])?.firstFlag == true
    }

    var pageTime: Double { windowClock?.now() ?? LoomHostClock.now }

    func scrollFlight(_ scroll: Element) -> (shown: CGFloat, goal: CGFloat, remaining: Double)? {
        guard ownsScroll(scroll), let id = scroll.scrollInstance, var place = handle?.observe([.string("scrollOffsets"), .int(Int(truncatingIfNeeded: id))]),
              place.double() != nil, let shown = place.double(), let goal = place.double(), let end = place.double() else { return nil }
        return (CGFloat(shown), CGFloat(goal), max(0, end - pageTime))
    }
}

package protocol LoomScrollSurface: AnyObject { func advanceScroll(at time: Double) -> Bool }

package final class LoomScrollReplies {
    package final class Entry {
        package weak var scroll: Element?
        package let ticket: LoomScrollTicket
        fileprivate(set) package var landed: Bool?
        fileprivate var callbacks: [(Bool) -> Void] = []

        fileprivate init(_ scroll: Element, _ ticket: LoomScrollTicket) { (self.scroll, self.ticket) = (scroll, ticket) }
        fileprivate func matches(_ number: UInt64, on page: UInt64?) -> Bool { ticket.number == number && ticket.page == page }
        package func finish(_ landed: Bool) { let pending = callbacks; callbacks = []; pending.forEach { $0(landed) } }
    }

    package init() {}
    package private(set) var entries: [Entry] = []
    package func entry(_ element: Element) -> Entry? { entries.first { $0.scroll === element } }
    package func listen(_ element: Element, _ ticket: LoomScrollTicket, _ reply: ((Bool) -> Void)?) -> Entry {
        let entry = Entry(element, ticket)
        if let reply { entry.callbacks.append(reply) }
        entries.append(entry); return entry
    }
    package func join(_ ticket: LoomScrollTicket, _ reply: ((Bool) -> Void)?) {
        guard let reply else { return }
        if let entry = entries.first(where: { $0.matches(ticket.number, on: ticket.page) }) { entry.callbacks.append(reply) } else { reply(false) }
    }
    package func take(_ ticket: LoomScrollTicket) -> Entry? {
        guard ticket.number != 0, let index = entries.firstIndex(where: { $0.matches(ticket.number, on: ticket.page) }) else { return nil }
        return entries.remove(at: index)
    }
    package func end(_ number: UInt64, on page: UInt64?, landed: Bool) -> Bool {
        guard let entry = entries.first(where: { $0.matches(number, on: page) }) else { return false }
        entry.landed = landed; return true
    }
    package func finish(landed: Bool) { for entry in entries where entry.landed == landed { take(entry.ticket)?.finish(landed) } }
    package func detach() -> [Entry] { defer { entries = [] }; return entries }
}
