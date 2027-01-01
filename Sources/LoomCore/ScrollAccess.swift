import LoomGeometry

extension Element {
    public var scrollPosition: CGFloat {
        get { kind == .hscroll ? scrollOffset.x : scrollOffset.y }
        set { if kind == .hscroll { scrollOffset.x = newValue } else { scrollOffset.y = newValue } }
    }

    public var overscroll: CGFloat { scrollPosition - min(max(0, scrollPosition), furthestScrollOffset) }

    public var furthestScrollOffset: CGFloat { kind == .hscroll ? max(0, contentSize.width - frame.width) : maxScrollOffset }

    public func clampedScrollOffset(_ offset: CGFloat) -> CGFloat { min(max(0, offset), furthestScrollOffset) }

    public func settleScroll(at offset: CGFloat) {
        scrollPosition = offset
        if kind != .hscroll { sticksToBottom = offset >= maxScrollOffset - 0.5 }
    }

    public func moveScroll(by distance: CGFloat) -> Bool {
        let target = clampedScrollOffset(scrollPosition + distance)
        guard target != scrollPosition else { return false }
        settleScroll(at: target)
        return true
    }
}
