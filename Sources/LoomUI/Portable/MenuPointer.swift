enum LoomMenuPointer {
    static func openingPressTarget<Levels: BidirectionalCollection>(dragged: Bool, levels: Levels, contains: (Levels.Element) -> Bool,
                                          row: (Levels.Element) -> Int?) -> (Levels.Element, Int)? {
        guard dragged, let level = levels.last(where: contains), let row = row(level) else { return nil }
        return (level, row)
    }
}
