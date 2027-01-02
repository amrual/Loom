import Foundation
import LoomCore

@_spi(LoomDesktop) public struct LoomReloadState {
    public let slots: [String: Value]
    package let row: LoomHeldRow?
    private let first: CGFloat?
    private var scrolls: [(id: String, kind: NodeKind, offset: CGFloat)] = []

    public init(_ runtime: LoomRustSession) {
        slots = Self.slots(of: runtime)
        let list = runtime.root.scroll { $0.kind == .scroll }
        var r = runtime.pageSession?.handle?.observe([.string("heldRow"), .int(-1), .double(0)])
        let offset = r?.double()
        row = offset.flatMap { y in r?.value().map { LoomHeldRow(key: $0, offset: y) } }
        first = list?.scrollPosition
        runtime.root.forEachDescendant { e in
            guard e.kind.isScroll, e !== list, !e.isPager, !e.style.id.isEmpty, !e.isInactiveAlternative else { return }
            let offset = e.leadingScrollOffset(e.scrollPosition)
            if offset != 0 { scrolls.append((e.style.id, e.kind, offset)) }
        }
    }

    static func slots(of runtime: LoomRustSession) -> [String: Value] {
        let secrets = runtime.secretSlotNames
        let carried = runtime.carriedSlots()
        return runtime.document.state.reduce(into: [:]) { slots, state in
            guard !secrets.contains(state.name), carried?.contains(state.name) != false else { return }
            slots[state.name] = runtime.value(of: state.name)
        }
    }

    public func restoreScrolls(in runtime: LoomRustSession, _ place: (_ scroll: Element, _ offset: CGFloat) -> Void) {
        if row == nil, let first, let scroll = runtime.root.scroll(where: { $0.kind == .scroll }) { place(scroll, first) }
        for (id, kind, offset) in scrolls {
            if let scroll = runtime.root.scroll(where: { $0.kind == kind && $0.style.id == id }) { place(scroll, scroll.leadingScrollOffset(offset)) }
        }
    }
}

#if LOOM_PORTABLE
extension LoomReloadState {
    func hold(in view: LoomView, updateImmediately: Bool) {
        if let row { view.setScrollPosition(LoomScrollPosition(key: row.key, offset: row.offset), updateImmediately: updateImmediately) }
    }

    func restore(in view: LoomView) {
        if row != nil { view.setScrollPosition(nil) }
        restoreScrolls(in: view.runtime) { scroll, offset in
            let distance = offset - scroll.scrollPosition
            if scroll.kind == .scroll { view.scroll(scroll, by: distance) } else { view.scroll(scroll, byX: distance) }
        }
    }
}
#endif

private extension Element {
    func scroll(where matches: (Element) -> Bool) -> Element? {
        if matches(self) { return self }
        for child in children where hostsChosenAlternative(child) { if let found = child.scroll(where: matches) { return found } }
        return nil
    }
}
