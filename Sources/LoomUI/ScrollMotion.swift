import CLoomBridge
import Foundation
import LoomCore

extension LoomView {
    public func scroll(_ e: Element, toOffset y: CGFloat, position: LoomScrollPosition? = nil, animated: Bool, duration: Double = 0.35, timing explicitTiming: LoomTiming? = nil, completion: ((Bool) -> Void)? = nil) {
        let isEnd = y > 0 && y == e.maxScrollOffset
        restSwiftScrolls()
        let old = e.scrollPosition, flight = rustPage?.jump(e)
        let target = isEnd ? e.maxScrollOffset : y
        let decision = runtime.scrollOrder(e, from: old, presented: flight.map { CGFloat($0.value) } ?? old, to: target, animated: animated && rustPage?.isLive == true,
                                           duration: duration, timing: explicitTiming, row: position?.row, layer: true)
        guard decision.accepted, !decision.ignore else { completion?(decision.accepted); return }
        releaseHeldPositionForNavigation(e); layerScroll?.reset(e)
        let ticket = decision.ticket
        if decision.join {
            scrollReplies.join(ticket, completion)
            if let entry = scrollReplies.entry(e) { finishScroll(entry, after: flight?.remaining ?? 0) }
            return
        }
        let replaced = scrollReplies.take(decision.replaced)
        defer { replaced?.finish(false) }
        if flight != nil { _ = rustPage?.jump(e, stop: true) }
        if let position { _ = land(position, in: e) }
        guard ticket.number != 0, let page = rustPage else {
            if position == nil { moveScroll(e, by: decision.moveBy) }
            completion?(true)
            return
        }
        if position == nil { navigateScroll(e, by: decision.moveBy) }
        let frame = loom_scroll_install(ticket, old, e.scrollPosition, e.maxScrollOffset, renderer.scale, 0)
        guard frame.active else { completion?(frame.landed); return }
        if frame.displacement != 0 { page.installJump(e, frame.displacement, duration, explicitTiming) }
        finishScroll(scrollReplies.listen(e, ticket, frame, completion), after: duration)
    }

    private func finishScroll(_ entry: LoomScrollReplies.Entry, after interval: Double) {
        scheduleScrollCompletion(interval) { [weak self, weak entry] in
            guard let self, let entry, runtime.handle?.id == entry.ticket.page, let reply = scrollReplies.take(entry.ticket) else { return }
            let frame = loom_scroll_jump_displacement(reply.ticket, Double(reply.scroll?.scrollPosition ?? .nan), Double(reply.scroll?.maxScrollOffset ?? 0), reply.frame.end)
            reply.finish(frame.landed)
        }
    }

    public func scrollFlight(of e: Element) -> (from: CGFloat, remaining: Double)? {
        rustScrollSurface ? rustPage?.jump(e).map { (CGFloat($0.value), $0.remaining) } : nil
    }
    public func restingScrollOffset(of e: Element) -> CGFloat { e.scrollPosition }
    func catchNavigation(_ e: Element) {
        guard rustScrollSurface, let flight = rustPage?.jump(e, stop: true) else { return }
        let old = e.scrollPosition
        let decision = runtime.scrollOrder(e, from: old, presented: flight.value, to: CGFloat(flight.value) - old, animated: false, duration: 0, timing: nil, relative: true, layer: true)
        if decision.accepted { moveScroll(e, by: decision.moveBy) }
        scrollReplies.take(decision.replaced)?.finish(false)
    }
    func visibleOffsetY(_ e: Element) -> CGFloat {
        if e.kind == .hscroll { return 0 }
        return (rustScrollSurface ? rustPage?.jump(e).map { CGFloat($0.value) } : nil) ?? restingScrollOffset(of: e)
    }
    public func visualScrollOffset(of e: Element) -> CGPoint {
        if rustScrollSurface { return e.kind == .hscroll ? CGPoint(x: e.scrollPosition, y: 0) : CGPoint(x: 0, y: visibleOffsetY(e)) }
        return e.scrollOffset
    }
}
