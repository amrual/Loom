import LoomGeometry

extension Element {
    public func leadingScrollOffset(_ x: CGFloat) -> CGFloat {
        mirrorsPlainWheel ? furthestScrollOffset - x : x
    }

    public var mirrorsPlainWheel: Bool { kind == .hscroll && rightToLeft && !isPager }

    public func plainWheelDistance(_ dy: CGFloat) -> CGFloat { mirrorsPlainWheel ? dy : -dy }

    public func passingWheelDistance(_ dy: CGFloat) -> CGFloat? {
        guard kind == .hscroll, style.stripPassesWheel, dy != 0 else { return nil }
        let distance = plainWheelDistance(dy)
        return clampedScrollOffset(scrollOffset.x + distance) == scrollOffset.x ? nil : distance
    }

    public func takesStripWheel(dx: CGFloat, dy: CGFloat, precise: Bool, phaseIsEmpty: Bool = true) -> Bool {
        !style.stripWheel || abs(dx) > abs(dy) || (!precise && phaseIsEmpty && passingWheelDistance(dy) != nil)
    }
}

public final class LoomLoadMoreTracker {
    public init() {}

    public func check(_ runtime: LoomRustSession, scrolled _: Element? = nil, request: (String) -> Void) {
        guard runtime.hasLoadMore, let page = runtime.pageSession,
              var ids = page.handle?.observe([.string("loadMore")]) else { return }
        while let id = ids.text() { request(id) }
    }
}
