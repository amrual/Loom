import CLoomBridge
import LoomCore

struct LoomMenuKeepOpenToken<Owner: AnyObject> {
    private weak var owner: Owner?

    mutating func arm(from candidates: [Owner], matching: (Owner) -> Bool) {
        if let found = candidates.last(where: matching) { owner = found }
    }

    mutating func consume(for candidate: Owner) -> Bool {
        guard let owner, owner === candidate else { return false }
        self.owner = nil
        return true
    }
}

enum LoomMenuEventPolicy {
    struct EventKind: Equatable {
        let code: UInt32
        static func keyDown(_ key: UInt16) -> Self { Self(code: 65536 + UInt32(key)) }
        static let leftMouseDown = Self(code: 0), rightMouseDown = Self(code: 1), otherMouseDown = Self(code: 2)
        static let leftMouseUp = Self(code: 3), rightMouseUp = Self(code: 4)
        static let mouseMoved = Self(code: 5), mouseEntered = Self(code: 6), mouseExited = Self(code: 7)
        static let scrollWheel = Self(code: 8), other = Self(code: 9)
    }

    static func route(_ event: EventKind, stack: UInt64 = 0, context: LoomMenuContext, interacted: inout Bool, wake: (Double) -> Void = { _ in }, consumeKeepOpen: () -> Bool = { false }) -> (action: Int, swallow: Bool) {
        var asked = LoomMenuEvent()
        asked.kind = LoomMenuEventRoute
        asked.seen = LoomMenuSeen(code: event.code, context: context, interacted: interacted)
        let r = loom_menu_stack(stack, asked, nil, 0, nil, 0, nil, 0, nil, 0)
        wake(r.wake)
        interacted = r.interacted
        if r.consumeToken, consumeKeepOpen(), r.action == LoomMenuRouteCloseAsync {
            return (LoomMenuRoutePass, false)
        }
        return (Int(r.action), r.swallow)
    }
}
