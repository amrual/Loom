import CLoomHost
import Foundation
import LoomCore

extension Screen {
    func tabStop(after current: Element? = nil, back: Bool = false) -> Element? {
        var paths: [ObjectIdentifier: [Value]] = [:]
        let previous = current.flatMap { runtime.pagePath(to: $0, &paths) }.map(Value.list) ?? .null
        guard var r = runtime.request([.string("keyboardStep"), .bool(false), .bool(!back), previous], observing: true),
              r.byte() != nil, let id = r.integer(8) else { return nil }
        return runtime.projectedElement(instance: id)
    }

    var focusRing: (frame: CGRect, radius: CGFloat)? {
        guard focused != nil, var ring = runtime.pageSession?.handle?.observe([.string("tabRing")]), ring.count() != nil, let frame = ring.rect(), let radius = ring.double() else { return nil }
        return (frame, CGFloat(radius))
    }

    public func endsOwnStep() -> Bool { closeSwipes() || operate("escape") }

    func operate(_ name: String, modifiers: UInt32 = 0) -> Bool {
        guard focused != nil, hostHasFocus else { return nestedScreens.contains { $0.operate(name, modifiers: modifiers) } }
        guard let takes = hostedPage?.focusTakes(name) else { return true }
        if name != "escape", let host = hosting, host.parent.isBusy(host.element) {
            return takes || LoomFocusedControlKey.consumesWhenBusy(name)
        }
        if takes { rustKey(name, modifiers: modifiers, window: nil, reserved: true) }
        return takes
    }
}
