import LoomGeometry

extension Element {
    var passesRowModifiers: Bool { kind.isTransparent && kind != .forEach }

    public var pinnedHeader: (row: Element, dy: CGFloat)? {
        guard let pin = headerPin, pin.dy > 0, let row = lazyRows?[pin.index] else { return nil }
        return (row, pin.dy)
    }

    public func pinnedShift(of child: Element) -> CGFloat? {
        var loop = self, row = child
        while loop.kind != .forEach {
            guard loop.kind.isTransparent, let parent = loop.parent else { return nil }
            row = loop
            loop = parent
        }
        guard let pin = loop.headerPin, pin.dy > 0, loop.lazyRows?[pin.index] === row else { return nil }
        var parent = loop.parent
        while let element = parent, element.passesRowModifiers { parent = element.parent }
        if parent?.kind == .forEach { return nil }
        if !pin.mixed { return child === row ? pin.dy : nil }
        guard child !== row, !child.passesRowModifiers, loop.lazyState.stickyNodes.contains(child.node) else { return nil }
        var view = child
        while view !== row {
            guard !view.style.hidden, let parent = view.parent else { return nil }
            view = parent
        }
        return pin.dy
    }
}
