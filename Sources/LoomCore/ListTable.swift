public struct LoomReversedListIndex {
    private var count = 0
    private var base = 0
    private var indices: [Int32] = []
    private var sparse: [Int: Int] = [:]

    public init(_ keys: [Int] = []) {
        count = keys.count
        guard let first = keys.first else { return }
        var lower = first
        var upper = first
        for key in keys {
            if key < lower { lower = key }
            if key > upper { upper = key }
        }
        if count < Int32.max, upper &- lower >= 0, upper &- lower < count * 2 + 64 {
            base = lower
            indices = [Int32](repeating: -1, count: upper - lower + 1)
            for (index, key) in keys.enumerated() {
                indices[key - lower] = Int32(index)
            }
        } else {
            sparse.reserveCapacity(count)
            for (index, key) in keys.enumerated() {
                sparse[key] = index
            }
        }
    }

    public subscript(key: Int) -> Int? {
        let orderIndex: Int
        if indices.isEmpty {
            guard let stored = sparse[key] else { return nil }
            orderIndex = stored
        } else {
            let offset = key &- base
            guard indices.indices.contains(offset) else { return nil }
            let stored = indices[offset]
            guard stored >= 0 else { return nil }
            orderIndex = Int(stored)
        }
        return count - 1 - orderIndex
    }

    public mutating func applyInsert(at insertionIndex: Int, inserted: ArraySlice<Int>, tail: ArraySlice<Int>, total: Int) -> Bool {
        guard count > 0, total < Int32.max, total == count + inserted.count, insertionIndex >= 0, insertionIndex == count - tail.count else { return false }
        if indices.isEmpty {
            for (offset, key) in inserted.enumerated() {
                sparse[key] = insertionIndex + offset
            }
            for (offset, key) in tail.enumerated() {
                sparse[key] = insertionIndex + inserted.count + offset
            }
            count = total
            return true
        }
        var neededUpper = base + (indices.count - 1)
        for key in inserted {
            if key < base { return false }
            if key > neededUpper { neededUpper = key }
        }
        let newSpan = (neededUpper &- base) &+ 1
        guard newSpan > 0, newSpan < total * 2 + 64, tail.allSatisfy({ indices.indices.contains($0 &- base) }) else { return false }
        if newSpan > indices.count {
            indices.append(contentsOf: repeatElement(-1, count: newSpan - indices.count))
        }
        for (offset, key) in inserted.enumerated() {
            indices[key - base] = Int32(insertionIndex + offset)
        }
        for (offset, key) in tail.enumerated() {
            indices[key - base] = Int32(insertionIndex + inserted.count + offset)
        }
        count = total
        return true
    }

    public mutating func applyRemove(at removalIndex: Int, removed: ArraySlice<Int>, tail: ArraySlice<Int>, total: Int) -> Bool {
        guard total >= 0, total == count - removed.count, removalIndex == total - tail.count, removalIndex >= 0 else { return false }
        guard total > 0 else {
            self = Self()
            return true
        }
        if indices.isEmpty {
            for key in removed {
                sparse.removeValue(forKey: key)
            }
            for (offset, key) in tail.enumerated() {
                sparse[key] = removalIndex + offset
            }
            count = total
            return true
        }
        guard indices.count <= total * 2 + 64, tail.allSatisfy({ indices.indices.contains($0 &- base) }) else { return false }
        for key in removed {
            let offset = key &- base
            if offset >= 0, offset < indices.count {
                indices[offset] = -1
            }
        }
        for (offset, key) in tail.enumerated() {
            indices[key - base] = Int32(removalIndex + offset)
        }
        count = total
        return true
    }
}

public struct LoomListChange {
    fileprivate let sourceCount: Int
    public let head: Int
    public let shift: Int
    public let positions: [Int]

    public init?(from previousCount: Int, to count: Int, prefixLimit: Int, invalidated: Set<Int>,
                 sameKey: (Int, Int) -> Bool, unchanged: (Int, Int) -> Bool) {
        guard previousCount >= 0, count > 0, prefixLimit >= 0 else { return nil }
        let delta = count - previousCount
        let common = min(count, previousCount)
        guard abs(delta) <= 16 else { return nil }
        var start = 0
        if delta != 0 {
            while start < common, start < 32, sameKey(start, start) { start += 1 }
            guard start < 32 || start == common else { return nil }
        }
        var result = Set<Int>()
        for i in 0 ..< common {
            let current = i < start ? i : i + max(0, delta)
            let previous = i < start ? i : i + max(0, -delta)
            if unchanged(current, previous) { continue }
            guard result.count < 64, sameKey(current, previous) else { return nil }
            result.insert(current)
        }
        if max(count, previousCount) > prefixLimit, start < prefixLimit {
            let lower = max(start, prefixLimit + min(delta, 0))
            let upper = min(count, prefixLimit + max(delta, 0))
            result.formUnion(lower ..< upper)
        }
        for index in invalidated {
            guard index >= 0, index < previousCount else { return nil }
            if index < start {
                result.insert(index)
            } else if index >= start - min(delta, 0) {
                result.insert(index + delta)
            }
        }
        guard result.count <= 64 else { return nil }
        sourceCount = previousCount
        head = start
        shift = delta
        positions = result.filter { $0 < start || $0 >= start + delta }.sorted()
    }

    public func previousIndex(for index: Int) -> Int {
        index < head ? index : index - shift
    }

    public func applyReversed(to order: inout [Int], positions: inout LoomReversedListIndex,
                              inserting keys: [Int], retiring: (Int) -> Void) {
        if shift > 0 {
            let start = order.count - head
            order.insert(contentsOf: keys, at: start)
            if !positions.applyInsert(at: start, inserted: order[start ..< start + shift], tail: order[(start + shift)...], total: order.count) {
                positions = LoomReversedListIndex(order)
            }
        } else if shift < 0 {
            let end = order.count - head
            let start = end + shift
            for index in start ..< end { retiring(order[index]) }
            let updated = positions.applyRemove(at: start, removed: order[start ..< end], tail: order[end...], total: order.count + shift)
            order.removeSubrange(start ..< end)
            if !updated { positions = LoomReversedListIndex(order) }
        }
    }
}

public struct LoomReversedTableBatch {
    public typealias Row = (key: Int, value: Value)

    private let change: LoomListChange?
    private let keys: [Int]
    private let values: [Value]
    private let updates: [(index: Int, value: Value)]
    private let replaced: Range<Int>
    public let operations: [LoomListOp]?
    public let changesOrder: Bool
    public let previousCount: Int

    public init(count: Int, order: [Int], rows: [Value], change: LoomListChange? = nil,
                invalidating: (Int) -> Void = { _ in }, row: (Int) -> Row) {
        previousCount = rows.count
        var updates: [(index: Int, value: Value)] = []
        var edits: [LoomListOp]? = []
        let range: Range<Int>
        if let change, change.sourceCount == rows.count, order.count == rows.count, count - rows.count == change.shift {
            self.change = change
            updates.reserveCapacity(change.positions.count)
            for index in change.positions.reversed() {
                let old = rows.count - 1 - change.previousIndex(for: index)
                invalidating(order[old])
                let result = row(index)
                updates.append((old, result.value))
                if result.key != order[old] { edits = nil }
                if result.value != rows[old] { edits?.append(.update(key: .int(result.key), record: result.value, at: count - 1 - index)) }
            }
            range = change.head ..< change.head + max(0, change.shift)
            let end = rows.count - change.head
            replaced = end + min(0, change.shift) ..< end
        } else {
            self.change = nil
            edits = nil
            range = 0 ..< count
            replaced = 0 ..< 0
        }
        var keys: [Int] = [], values: [Value] = []
        keys.reserveCapacity(range.count)
        values.reserveCapacity(range.count)
        for index in range.reversed() {
            let result = row(index)
            keys.append(result.key)
            values.append(result.value)
        }
        let start = replaced.lowerBound
        self.keys = keys
        self.values = values
        self.updates = updates
        changesOrder = self.change.map { $0.shift != 0 } ?? (keys != order)
        if let edits, !rows.isEmpty, count <= VM.collectionLimit, replaced.count + values.count + edits.count <= 16 {
            operations = replaced.reversed().map { .remove(key: .int(order[$0]), at: $0) }
                + values.enumerated().map { .insert(at: start + $0.offset, record: $0.element) } + edits
        } else {
            operations = nil
        }
    }

    public func install(order: inout [Int], positions: inout LoomReversedListIndex, retiring: (Int) -> Void = { _ in }) {
        guard changesOrder else { return }
        if let change {
            change.applyReversed(to: &order, positions: &positions, inserting: keys, retiring: retiring)
        } else {
            order = keys
            positions = LoomReversedListIndex(keys)
        }
    }

    public func apply(to rows: inout [Value]) {
        guard change != nil else { return rows = values }
        for update in updates { rows[update.index] = update.value }
        rows.replaceSubrange(replaced, with: values)
    }
}
