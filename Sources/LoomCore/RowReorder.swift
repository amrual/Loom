struct RowMoves {
    let rows: ClosedRange<Int>, destinations: ClosedRange<Int>

    static func read(_ reader: inout LoomRustReader) -> Self? {
        guard let start = reader.count(), let end = reader.count(), start <= end,
              let low = reader.count(), let high = reader.count(), low <= high else { return nil }
        return Self(rows: start...end, destinations: low...high)
    }
}

public extension Element {
    var reorderableRow: (loop: Element, row: Element)? {
        var node: Element? = self
        while let row = node {
            if row.kind == .group, let loop = row.parent, loop.kind == .forEach, loop.style.onMove != nil { return (loop, row) }
            node = row.parent
        }
        return nil
    }

    func reorderIndex(of row: Element) -> Int? {
        isLazy ? row.locals.last?.asInt : children.firstIndex { $0 === row }
    }

    func movableRange(around index: Int) -> ClosedRange<Int>? {
        lazyState.rowMoves?.first { $0.rows.contains(index) }?.destinations
    }
}
