import CLoomBridge
import Foundation

public extension LoomScrollRequest {
    func resolveTarget(target: Element? = nil, in runtime: LoomRustSession, find: (String) -> Element?, onRealized: (Element) -> Void) -> Element? {
        var found = target ?? find(id)
        var row: Element?
        while found == nil, let created = runtime.realizeRow(withId: id, in: row) {
            onRealized(created)
            found = find(id)
            row = created
        }
        guard let element = found, !sequence(first: element, next: { $0.parent }).contains(where: { $0.style.hidden }) else { return nil }
        return element
    }

    package func submit(to page: UInt64, queues: Bool) -> LoomScrollJump {
        enqueue { name, kind, anchor, value, animated in
            let bytes = Array(name.utf8), key = Array(anchor.utf8)
            return loom_scroll_enqueue(page, bytes, bytes.count, kind, key, key.count, value, animated, queues)
        }
    }

    func destination(in runtime: LoomRustSession) -> (scroll: Element, offset: CGFloat, sticksToBottom: Bool)? {
        guard let page = runtime.pageSession?.handle else { return nil }
        let jump = submit(to: page.id, queues: false)
        guard jump.identity != .max, let scroll = runtime.projectedElement(instance: jump.identity) else { return nil }
        return (scroll, CGFloat(jump.offset), jump.sticks_to_bottom)
    }
}
