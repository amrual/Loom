import LoomGeometry

extension Element {
    package func row(before y: CGFloat) -> Int {
        let index = max(0, rowOffsets.prefixEnd { $0 < y } - 1)
        let columns = gridColumns
        guard columns > 1 else { return index }
        let headers = sectionRows ?? []
        let end = headers.prefixEnd { $0 <= index }
        let start = end == 0 ? 0 : headers[end - 1] + 1
        return index < start ? index : index - (index - start) % columns
    }
}

extension LoomRustSession {
    @discardableResult
    package func realizeRevealedRows() -> Bool {
        var changed = false
        for rows in lazyForEaches where rows.layoutParentKind == .hlist && !rows.isConcealed {
            var node = rows.layoutParent?.layoutParent
            while let current = node, current.kind != .hscroll { node = current.layoutParent }
            if let id = node?.unrealisedRevealId, realizeRow(withId: id, in: rows) != nil { changed = true }
        }
        return changed
    }
}

extension Element {
    public var unrealisedRevealId: String? {
        guard kind == .hscroll else { return nil }
        let id = style.text
        guard !id.isEmpty, revealed != id, layoutDescendant(id: id) == nil else { return nil }
        return id
    }

    func layoutDescendant(id: String) -> Element? {
        for c in layoutChildren {
            if c.storedStyle.id == id { return c }
            if let d = c.layoutDescendant(id: id) { return d }
        }
        return nil
    }
}
