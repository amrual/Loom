import Foundation
import CLoomBridge

public enum LoomListOps {
    public static var enabled: Bool = ProcessInfo.processInfo.environment["TG_LOOM_LIST_OPS"] != "0"
}

public enum LoomListOp: Equatable, Sendable {
    case keyed(String, Value)
    case insert(at: Int, record: Value)
    case update(key: Value, record: Value, at: Int? = nil)
    case patch(key: Value, fields: [String: Value], at: Int? = nil)
    case remove(key: Value, at: Int? = nil)
    case move(key: Value, to: Int, from: Int? = nil)

    public var changesStructure: Bool {
        switch self {
        case .keyed, .insert, .remove, .move: return true
        case .update, .patch: return false
        }
    }
}

public enum LoomListMerge {
    public struct Result<T> {
        public let removed: [Int]
        public let inserted: [(newIndex: Int, item: T, oldIndex: Int?)]
        public let updated: [(newIndex: Int, item: T, oldIndex: Int)]

        @inlinable
        public init(removed: [Int], inserted: [(newIndex: Int, item: T, oldIndex: Int?)], updated: [(newIndex: Int, item: T, oldIndex: Int)]) {
            self.removed = removed
            self.inserted = inserted
            self.updated = updated
        }
    }

    @inlinable
    public static func mergeSorted<Rows: RandomAccessCollection, ID: Hashable>(
        left: Rows,
        right: Rows,
        id: (Rows.Element) -> ID,
        isEqual: (Rows.Element, Rows.Element) -> Bool,
        comesBefore: (Rows.Element, Rows.Element) -> Bool,
        assumeLeftSorted: Bool = false
    ) -> Result<Rows.Element>? where Rows.Index == Int {
        guard var matched = sortedMatches(left, right, id, comesBefore, assumeLeftSorted) else { return nil }
        return plan(&matched, left, right, isEqual)
    }

    @inlinable
    static func sortedMatches<Rows: RandomAccessCollection, ID: Hashable>(
        _ left: Rows, _ right: Rows, _ id: (Rows.Element) -> ID,
        _ comesBefore: (Rows.Element, Rows.Element) -> Bool, _ assumeLeftSorted: Bool
    ) -> [Int]? where Rows.Index == Int {
        func old(_ i: Int) -> Rows.Element { left[left.startIndex + i] }
        func isOrdered(_ i: Int) -> Bool { assumeLeftSorted || i == 0 || !comesBefore(old(i), old(i - 1)) }
        var matched = [Int](repeating: -1, count: right.count), leaving: [Int] = [], added = 0, i = 0
        for (j, row) in right.enumerated() {
            if j > 0, comesBefore(row, right[right.startIndex + j - 1]) { return nil }
            let key = id(row)
            var isSame = false
            while i < left.count {
                isSame = id(old(i)) == key
                if isSame || comesBefore(row, old(i)) { break }
                guard isOrdered(i) else { return nil }
                leaving.append(i)
                i += 1
            }
            guard isSame else { added += 1; continue }
            guard isOrdered(i) else { return nil }
            matched[j] = i
            i += 1
        }
        for i in i ..< left.count {
            guard isOrdered(i) else { return nil }
            leaving.append(i)
        }
        if added > 0, !leaving.isEmpty {
            var rows = [ID: Int](minimumCapacity: leaving.count)
            for i in leaving { rows[id(old(i))] = i }
            for (j, row) in right.enumerated() where matched[j] == -1 { matched[j] = rows[id(row)].map { -2 - $0 } ?? -1 }
        }
        return matched
    }

    @inlinable
    public static func mergeKeyed<Rows: RandomAccessCollection, ID: Hashable>(
        left: Rows,
        right: Rows,
        id: (Rows.Element) -> ID,
        isEqual: (Rows.Element, Rows.Element) -> Bool
    ) -> Result<Rows.Element> where Rows.Index == Int {
        var matched = matches(left.map(id), right.map(id))
        return plan(&matched, left, right, isEqual)
    }

    @inlinable
    static func matches<ID: Hashable>(_ old: [ID], _ new: [ID]) -> [Int] {
        var matched = [Int](repeating: -1, count: new.count), start = 0, end = 0
        while start < min(old.count, new.count), old[start] == new[start] {
            matched[start] = start
            start += 1
        }
        while end < min(old.count, new.count) - start, old[old.count - end - 1] == new[new.count - end - 1] {
            end += 1
            matched[new.count - end] = old.count - end
        }
        guard start < new.count - end else { return matched }
        var rows = [ID: Int](minimumCapacity: old.count - end - start)
        for i in start ..< old.count - end { rows[old[i]] = i }
        for j in start ..< new.count - end { matched[j] = rows[new[j]] ?? -1 }
        return matched
    }

    @inlinable
    static func plan<Rows: RandomAccessCollection>(
        _ matched: inout [Int], _ left: Rows, _ right: Rows, _ isEqual: (Rows.Element, Rows.Element) -> Bool
    ) -> Result<Rows.Element> where Rows.Index == Int {
        var removed = [Int](repeating: 0, count: left.count)
        removed.removeLast(left.count - loom_list_merge(&matched, matched.count, &removed, removed.count))
        var inserted: [(newIndex: Int, item: Rows.Element, oldIndex: Int?)] = []
        var updated: [(newIndex: Int, item: Rows.Element, oldIndex: Int)] = []
        for (i, (j, row)) in zip(matched, right.enumerated()) {
            if i < 0 {
                inserted.append((j, row, i == -1 ? nil : -2 - i))
            } else if !isEqual(left[left.startIndex + i], row) {
                updated.append((j, row, i))
            }
        }
        return Result(removed: removed, inserted: inserted, updated: updated)
    }

    public static func diffUpdateOp(key: Value, old: Value, new: Value, at index: Int) -> LoomListOp? {
        let update = LoomListOp.update(key: key, record: new, at: index)
        guard case let .record(a) = old, case let .record(b) = new else { return LazyEdit.same(old, new) ? nil : update }
        if a.sameStorage(as: b) { return nil }
        let limit = min((b.count - 1) / 2, LoomShape.linearLimit)
        let left = a.values, right = b.values, aligned = a.shape.hasSameKeys(as: b.shape)
        var first = 0, changed = 0, unmatched = aligned ? 0 : a.count, rest: [Int] = []
        for i in right.indices {
            if aligned {
                if LazyEdit.same(left[i], right[i]) { continue }
            } else if let prior = a[b.shape.keys[i]] {
                unmatched -= 1
                if LazyEdit.same(prior, right[i]) { continue }
            }
            guard changed < limit else { return update }
            if changed == 0 { first = i } else { rest.append(i) }
            changed += 1
        }
        guard unmatched == 0 else { return update }
        guard changed != 0 else { return nil }
        var fields = [b.shape.keys[first]: right[first]]
        for i in rest { fields[b.shape.keys[i]] = right[i] }
        return .patch(key: key, fields: fields, at: index)
    }
}
