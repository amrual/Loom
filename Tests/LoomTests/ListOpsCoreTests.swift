import XCTest
import LoomCompiler
@testable import LoomCore

final class ListOpsCoreTests: XCTestCase {
    func testDocumentRowHeightsFollowKeyedChangesAndOuterState() throws {
        let source = """
        state rows = [["id":"a", "h":21], ["id":"b", "h":34]]
        state extra = 2
        List {
            for row in rows key row.id { Text(row.id).frame(height: row.h + extra) }.rowHeight(row.h + extra)
        }
        """
        let runtime = try loomRuntime(source, trust: .app, encoded: true)
        runtime.rowHeightHint = { _, _ in 99 }
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        XCTAssertEqual(list.rowHeights, [23, 36])
        runtime.set("extra", .int(4))
        _ = runtime.flush()
        XCTAssertEqual(list.rowHeights, [25, 38])
        XCTAssertTrue(runtime.applyListOps("rows", [.remove(key: .string("a")), .insert(at: 1, record: .record(["id": .string("c"), "h": .int(47)]))]))
        _ = runtime.flush()
        XCTAssertEqual(list.rowHeights, [38, 51])
        runtime.set("extra", .int(5))
        runtime.set("rows", .list([.record(["id": .string("c"), "h": .int(51)]), .record(["id": .string("b"), "h": .int(34)])]))
        _ = runtime.flush()
        XCTAssertEqual(list.rowHeights, [56, 39])
    }

    func testAChangedRowKeepsItsMeasuredHeightInsteadOfItsHint() throws {
        let document = try LoomCompiler.compile("""
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for row in rows key row.id { Rect().frame(height: 30).id(row.id) }.rowHeight(20)
            }
        }
        """)
        var rows: [Value] = (0..<6).map { ["id": .string("row\($0)"), "read": false] }
        let runtime = LoomRustSession(document: document, initialState: ["rows": .list(rows)])
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        for index in rows.indices { runtime.realize(list, row: index) }
        let engine = LoomHostLayout(measurer: FixedMeasurer())
        engine.placePage(runtime, in: CGSize(width: 320, height: 480))
        rows[1] = ["id": "row1", "read": true]
        runtime.set("rows", .list(rows))
        _ = runtime.flush()
        engine.placePage(runtime, in: CGSize(width: 320, height: 480))
        XCTAssertEqual(list.rowHeights, [30, 30, 30, 30, 30, 30])
        XCTAssertEqual(list.lazyRows?.compactMap { $0?.children.first?.frame.minY }, [0, 30, 60, 90, 120, 150])
    }

    func testListEditsChangeTheRowTablesInPlace() throws {
        let runtime = try loomRuntime("state rows = range(200)\nList { for row in rows key row { Text(str(row)).frame(height: 20) } }", trust: .app)
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        let engine = LoomHostLayout(measurer: FixedMeasurer()), size = CGSize(width: 300, height: 400), reserved = 4_000
        for index in 0..<20 { runtime.realize(list, row: index) }
        engine.placePage(runtime, in: size)
        list.lazyRows?.reserveCapacity(reserved)
        list.rowHeights.reserveCapacity(reserved)
        list.rowOffsets.reserveCapacity(reserved)
        func assertInPlace(_ name: String) {
            XCTAssertGreaterThanOrEqual(list.lazyRows?.capacity ?? 0, reserved, "\(name): rows")
            XCTAssertGreaterThanOrEqual(list.rowHeights.capacity, reserved, "\(name): heights")
            XCTAssertGreaterThanOrEqual(list.rowOffsets.capacity, reserved, "\(name): offsets")
        }
        assertInPlace("before")
        let edits: [(String, [LoomListOp])] = [
            ("insertion", [.insert(at: 0, record: .int(1_000))]),
            ("removal", [.remove(key: .int(3), at: nil)]),
            ("move", [.move(key: .int(150), to: 0, from: nil)]),
            ("scattered insertions", (0..<20).map { .insert(at: $0 * 7, record: .int(2_000 + $0)) }),
            ("scattered removals", (0..<20).map { .remove(key: .int(20 + $0 * 5), at: nil) }),
        ]
        for (name, edit) in edits {
            XCTAssertTrue(runtime.applyListOps("rows", edit), name)
            _ = runtime.flush()
            assertInPlace(name)
            engine.placePage(runtime, in: size)
            assertInPlace("\(name), after the layout")
            XCTAssertEqual(list.lazyRows?.count, runtime.value(of: "rows")?.asList?.count, name)
        }
    }

    private func probe(_ name: String, _ body: @escaping ([Value]) -> Value) -> LoomLibraries {
        let function = LoomFunction(name, ["item"], kind: .pure, access: .public, summary: name)
        let libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "Row lookup", functions: [function])])
        libraries.implement("probe.\(name)", body)
        return libraries
    }

    func testRowIDSearchWaitsForBoundRowResourcesBeforeReadingPresentation() throws {
        var prepared: [Int] = []
        var reads: [Int] = []
        let libraries = probe("ready") { args in
            let item = args[0].asInt ?? -1
            reads.append(item)
            return .bool(prepared.contains(item))
        }
        let runtime = try loomRuntime(#"""
        import probe
        state rows = range(100)
        List {
            for item in rows key item {
                let ready = probe.ready(item)
                if ready {
                    Text("Ready").id("row-\(item)")
                } else {
                    Text("Waiting").id("row-\(item)")
                }
            }
        }
        """#, libraries: libraries, trust: .app)
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        XCTAssertTrue(runtime.bindLazyRowResources(to: list, prepare: { _, value in
            prepared.append(value.asInt ?? -1)
        }, retire: { _ in }))
        XCTAssertNil(runtime.realizeRow(withId: "missing", in: list))
        XCTAssertTrue(reads.isEmpty)
        XCTAssertTrue(prepared.isEmpty)
        let row = try XCTUnwrap(runtime.realizeRow(withId: "row-97", in: list))
        XCTAssertEqual(runtime.rowKey(of: row), 97)
        XCTAssertEqual(prepared, [97])
        XCTAssertEqual(reads, [97])
    }

    func testSingleDisplacementKeepsTheSameRowsAndBreaksTiesTowardLowerIndices() {
        let indices = Array(0..<32)
        for source in indices {
            for target in indices where source != target {
                var moved = indices
                moved.remove(at: source)
                moved.insert(source, at: target)
                let omitted = abs(target - source) == 1 ? max(target, source) : source
                let result = LoomListMerge.mergeKeyed(left: indices, right: moved, id: { $0 }, isEqual: ==)
                XCTAssertEqual(result.removed, [omitted])
                XCTAssertEqual(result.inserted.map(\.oldIndex), [omitted])
                XCTAssertEqual(result.inserted.first?.newIndex, moved.firstIndex(of: omitted))
                XCTAssertTrue(result.updated.isEmpty)
            }
        }
    }

    func testSectionMergesUseRelativePositionsForTrimmedSlices() throws {
        let left = [88, 17, 24, 31, 45, 99][1..<5]
        let right = [24, 42, 43, 144, 145, 17][1..<5]
        let sorted = try XCTUnwrap(LoomListMerge.mergeSorted(
            left: left, right: right, id: { $0 % 100 }, isEqual: ==, comesBefore: { $0 % 100 < $1 % 100 }
        ))
        XCTAssertEqual(sorted.removed, [0, 1, 2])
        XCTAssertEqual(sorted.updated.map(\.oldIndex), [3])
        XCTAssertEqual(sorted.updated.map(\.newIndex), [3])
        let reordered = [70, 71, 145, 17, 31, 77, 24][2..<6]
        let keyed = LoomListMerge.mergeKeyed(left: left, right: reordered, id: { $0 % 100 }, isEqual: ==)
        XCTAssertEqual(keyed.removed, [1, 3])
        XCTAssertEqual(keyed.inserted.map(\.oldIndex), [3, nil])
    }

    private struct Row: Equatable {
        let id: Int
        let rank: Int
    }

    func testBothMergesRebuildTheNewListAndKeepTheOrderOfTheRest() throws {
        var random = SeededGenerator(state: 0xB00C)
        for round in 0..<3_000 {
            let repeats = round % 3 == 0
            func list(_ count: Int) -> [Row] {
                var seen: Set<Int> = []
                let rows = (0..<count).map { _ in Row(id: random.next(repeats ? 9 : 40), rank: random.next(60)) }
                return rows.filter { repeats || seen.insert($0.id).inserted }.sorted { ($0.rank, $0.id) < ($1.rank, $1.id) }
            }
            let left = list(random.next(24)), right = list(random.next(24))
            let sorted = try XCTUnwrap(LoomListMerge.mergeSorted(left: left, right: right, id: \.id, isEqual: ==, comesBefore: { ($0.rank, $0.id) < ($1.rank, $1.id) }))
            let keyed = LoomListMerge.mergeKeyed(left: left[...], right: right[...], id: \.id, isEqual: ==)
            for merged in [sorted, keyed] {
                var rows = left
                for i in merged.removed.reversed() { rows.remove(at: i) }
                for (index, row, old) in merged.inserted {
                    rows.insert(row, at: index)
                    if let old { XCTAssertTrue(merged.removed.contains(old) && left[old].id == row.id) }
                }
                for (index, row, old) in merged.updated {
                    XCTAssertTrue(rows[index] == left[old] && left[old].id == row.id && left[old] != row)
                    rows[index] = row
                }
                XCTAssertEqual(rows, right, "\(left) \(right)")
                let moved = merged.inserted.compactMap(\.oldIndex)
                XCTAssertEqual(Set(moved).count, moved.count)
                guard !repeats else { continue }
                XCTAssertTrue(merged.inserted.allSatisfy { row in (row.oldIndex != nil) == left.contains { $0.id == row.item.id } })
                XCTAssertGreaterThanOrEqual(merged.removed.count, keyed.removed.count)
            }
        }
    }

    func testSortedInsertHintsHandleEmptySectionsAndLateDisorder() throws {
        let page = Array(0..<90)
        let initial = try XCTUnwrap(LoomListMerge.mergeSorted(left: [], right: page, id: { $0 }, isEqual: ==, comesBefore: <))
        XCTAssertEqual(initial.inserted.map(\.newIndex), page)
        XCTAssertTrue(initial.inserted.allSatisfy { $0.oldIndex == nil })
        let edited = page + [90, 91, 93, 92]
        XCTAssertNil(LoomListMerge.mergeSorted(left: page, right: edited, id: { $0 }, isEqual: ==, comesBefore: <))
        let tail = try XCTUnwrap(LoomListMerge.mergeSorted(left: page, right: page + [90], id: { $0 }, isEqual: { _, _ in false }, comesBefore: <))
        XCTAssertEqual(tail.updated.map(\.newIndex), page)
        XCTAssertEqual(tail.inserted.map(\.newIndex), [90])
        XCTAssertNil(tail.inserted.first?.oldIndex)
    }

    func testKeyedMergeRetainsSparseRowsAndLastDuplicateMatches() {
        let left = Array(0..<260) + [128]
        let right = [257, 0, 63, 64, 65, 127, 128, 900]
        let result = LoomListMerge.mergeKeyed(left: left, right: right, id: { $0 }, isEqual: { _, _ in false })
        XCTAssertEqual(result.updated.map(\.oldIndex), [0, 63, 64, 65, 127, 260])
        XCTAssertEqual(result.updated.map(\.newIndex), [1, 2, 3, 4, 5, 6])
        XCTAssertEqual(result.inserted.map(\.oldIndex), [257, nil])
        XCTAssertEqual(result.inserted.map(\.newIndex), [0, 7])
        XCTAssertEqual(result.removed, left.indices.filter { ![0, 63, 64, 65, 127, 260].contains($0) })
    }

    func testKeyedMergeMatchesBothEndsAcrossMovesAndInsertions() {
        let left = [7, 10, 20, 30, 40, 50, 60, 8][1..<7]
        let right = [9, 8, 10, 30, 20, 99, 40, 50, 60][2...]
        let result = LoomListMerge.mergeKeyed(left: left, right: right, id: { $0 }, isEqual: { _, _ in false })
        XCTAssertEqual(result.removed, [2])
        XCTAssertEqual(result.inserted.map(\.oldIndex), [2, nil])
        XCTAssertEqual(result.inserted.map(\.newIndex), [1, 3])
        XCTAssertEqual(result.updated.map(\.oldIndex), [0, 1, 3, 4, 5])
        XCTAssertEqual(result.updated.map(\.newIndex), [0, 2, 4, 5, 6])

        let reverse = LoomListMerge.mergeKeyed(left: right, right: left, id: { $0 }, isEqual: ==)
        XCTAssertEqual(reverse.removed, [2, 3])
        XCTAssertEqual(reverse.inserted.map(\.oldIndex), [2])
        XCTAssertEqual(reverse.inserted.map(\.newIndex), [1])
        XCTAssertTrue(reverse.updated.isEmpty)
    }

    func testARepeatedKeyIsMatchedOnce() {
        let keys = [1, 2, 3, 4]
        let repeated = [1, 2, 1, 3, 4]
        let oldDuplicate = LoomListMerge.mergeKeyed(left: repeated, right: keys, id: { $0 }, isEqual: ==)
        XCTAssertEqual(oldDuplicate.removed, [2])
        XCTAssertTrue(oldDuplicate.inserted.isEmpty)
        let newDuplicate = LoomListMerge.mergeKeyed(left: keys, right: repeated, id: { $0 }, isEqual: { _, _ in false })
        XCTAssertTrue(newDuplicate.removed.isEmpty)
        XCTAssertEqual(newDuplicate.inserted.map(\.newIndex), [2])
        XCTAssertEqual(newDuplicate.inserted.map(\.oldIndex), [nil])
        XCTAssertEqual(newDuplicate.updated.map(\.oldIndex), [0, 1, 2, 3])
    }

    func testSortedInsertionsLeaveTheRowsWithTheSameIDInPlace() throws {
        let base = (0..<512).map { Row(id: $0 % 311, rank: $0) }
        let left = base[13..<504]
        for count in [0, 1, 2, 3, 4, 8, 16, 30, 31, 32, 64, 125, 200] {
            for missing in [false, true] {
                let keys = [190, 12, 190, 303, 302, 16, 193, missing ? 900 : 192]
                let incoming = (0..<count).map { i in
                    Row(id: keys[i % keys.count], rank: -count + i)
                }
                let right = ([base[0]] + incoming + left).dropFirst()
                let merged = try XCTUnwrap(LoomListMerge.mergeSorted(
                    left: left, right: right, id: \.id, isEqual: ==, comesBefore: { $0.rank < $1.rank }
                ))
                XCTAssertEqual(merged.inserted.map(\.item), incoming)
                XCTAssertEqual(merged.inserted.map(\.newIndex), Array(incoming.indices))
                XCTAssertTrue(merged.inserted.allSatisfy { $0.oldIndex == nil })
                XCTAssertTrue(merged.removed.isEmpty)
                XCTAssertTrue(merged.updated.isEmpty)
            }
        }
    }

    func testSortedChatBumpsResolvePreviousIndicesWithinTheirSection() throws {
        let rows = (0..<512).map { Row(id: $0, rank: $0) }
        let section = rows[10...]
        let moved = [Row(id: 14, rank: 0)] + section.filter { $0.id != 14 }
        let result = try XCTUnwrap(LoomListMerge.mergeSorted(
            left: section, right: moved[...], id: \.id, isEqual: ==,
            comesBefore: { $0.rank < $1.rank }, assumeLeftSorted: true
        ))
        XCTAssertEqual(result.removed, [4])
        XCTAssertEqual(result.inserted.map(\.newIndex), [0])
        XCTAssertEqual(result.inserted.map(\.oldIndex), [4])
        XCTAssertTrue(result.updated.isEmpty)

        let repeated = rows + [Row(id: 14, rank: 512)]
        let single = try XCTUnwrap(LoomListMerge.mergeSorted(
            left: repeated[10...], right: moved[...], id: \.id, isEqual: ==, comesBefore: { $0.rank < $1.rank }
        ))
        XCTAssertEqual(single.inserted.map(\.oldIndex), [502])
        let incoming = [Row(id: 7, rank: -1)] + moved + [Row(id: 900, rank: 901)]
        let batch = try XCTUnwrap(LoomListMerge.mergeSorted(
            left: repeated[10...], right: incoming[...], id: \.id, isEqual: ==, comesBefore: { $0.rank < $1.rank }
        ))
        XCTAssertEqual(batch.inserted.map(\.oldIndex), [nil, 502, nil])
        XCTAssertEqual(batch.inserted.map(\.newIndex), [0, 1, 503])
        XCTAssertEqual(batch.removed, [4, 502])
    }

    func testARowGoesWholeWhenManyOfItsFieldsChanged() {
        func op(_ old: [String: Value], _ new: [String: Value]) -> LoomListOp? {
            LoomListMerge.diffUpdateOp(key: 1, old: .record(LoomRecord(old)), new: .record(LoomRecord(new)), at: 0)
        }
        for count in 0 ... 127 {
            let new = Dictionary(uniqueKeysWithValues: (0 ..< count).map { ("f\($0)", Value.int($0)) })
            let whole = LoomListOp.update(key: 1, record: .record(LoomRecord(new)), at: 0)
            var replaced = new, added = new, fields: [String: Value] = [:]
            XCTAssertNil(op(new, new), "\(count)")
            XCTAssertEqual(op(new.merging(["more": 0]) { $1 }, new), whole, "\(count) and one more")
            for changed in 0 ..< count {
                let name = "f\(changed)"
                fields[name] = new[name]
                replaced[name] = -1
                added[name] = nil
                let isSparse = changed < 12 && (changed + 1) * 2 < count
                let expected = isSparse ? LoomListOp.patch(key: 1, fields: fields, at: 0) : whole
                XCTAssertEqual(op(replaced, new), expected, "\(changed + 1) of \(count) replaced")
                XCTAssertEqual(op(added, new), expected, "\(changed + 1) of \(count) added")
            }
        }
    }

    func testMergeSortedMergeKeyedAndDiffUpdateOp() {
        struct Item: Equatable {
            let id: Int
            let order: Int
            let text: String
        }

        let left = ["a", "b", "c", "d"].enumerated().map { Item(id: $0 + 1, order: $0 + 1, text: $1) }
        let right = [left[0], Item(id: 3, order: 3, text: "c2"), left[3], Item(id: 5, order: 5, text: "e")]
        func merge(_ old: [Item], _ new: [Item]) -> LoomListMerge.Result<Item>? {
            LoomListMerge.mergeSorted(left: old, right: new, id: \.id, isEqual: ==, comesBefore: { $0.order < $1.order })
        }
        let sorted = merge(left, right)
        XCTAssertNotNil(sorted)
        XCTAssertEqual(sorted?.removed, [1])
        XCTAssertEqual(sorted?.inserted.map(\.newIndex), [3])
        XCTAssertEqual(sorted?.updated.map(\.newIndex), [1])
        let unsorted = [left[1], left[0]]
        XCTAssertNil(merge(unsorted, right))
        XCTAssertNil(merge(left, unsorted))

        let reordered = [
            Item(id: 4, order: 0, text: "d-moved"),
            Item(id: 1, order: 1, text: "a-edited"),
            Item(id: 5, order: 2, text: "e"),
            Item(id: 2, order: 3, text: "b"),
        ]
        let shape = LoomShape.of(sorted: ["a", "b", "id", "text"])
        func rec(_ item: Item) -> Value {
            .record(LoomRecord(shape: shape, values: [.int(1), .int(2), .int(item.id), .string(item.text)]))
        }
        let keyed = LoomListMerge.mergeKeyed(left: left, right: reordered, id: \.id, isEqual: ==)
        XCTAssertEqual(keyed.removed, [2, 3])
        XCTAssertEqual(keyed.inserted.map(\.newIndex), [0, 2])
        XCTAssertEqual(keyed.inserted.map(\.oldIndex), [3, nil])
        XCTAssertEqual(keyed.updated.map(\.newIndex), [1, 3])

        let baseRec = rec(left[0])
        func change(_ new: Value) -> LoomListOp? {
            LoomListMerge.diffUpdateOp(key: 1, old: baseRec, new: new, at: 0)
        }
        XCTAssertNil(change(baseRec))
        let oneFieldChanged: Value = .record(LoomRecord(shape: shape, values: [1, 2, 1, "z"]))
        XCTAssertEqual(change(oneFieldChanged), .patch(key: 1, fields: ["text": "z"], at: 0))
        let halfChanged: Value = .record(LoomRecord(shape: shape, values: [9, 2, 1, "z"]))
        XCTAssertEqual(change(halfChanged), .update(key: 1, record: halfChanged, at: 0))
        let widened: Value = .record(LoomRecord(shape: .of(sorted: ["a", "b", "c", "id", "text"]), values: [1, 2, 3, 1, "a"]))
        XCTAssertEqual(change(widened), .patch(key: 1, fields: ["c": 3], at: 0))
        let wide = LoomShape.of((0..<70).map(String.init))
        let before = LoomRecord(shape: wide, values: Array(repeating: .null, count: wide.count))
        let edits = [wide.keys[63]: Value.int(1), wide.keys[64]: .int(2), wide.keys[69]: .int(3)]
        let after = before.merging(edits)
        XCTAssertEqual(LoomListMerge.diffUpdateOp(key: 1, old: .record(before), new: .record(after), at: 0),
                       .patch(key: 1, fields: edits, at: 0))
        let smallerShape = LoomShape.of(sorted: ["id", "text"])
        let shrunk: Value = .record(LoomRecord(shape: smallerShape, values: [.int(1), .string("a")]))
        XCTAssertEqual(change(shrunk), .update(key: 1, record: shrunk, at: 0))
    }

    private func heightRow(_ id: Int) -> Value {
        .record(["id": .int(id), "h": .int(20 + abs(id) % 7)])
    }

    private func heightList(_ ids: [Int]) throws -> (LoomRustSession, Element) {
        let runtime = try loomRuntime("""
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for row in rows key row.id { Text(row.id).frame(height: row.h) }.rowHeight(row.h)
            }
        }
        """, state: ["rows": .list(ids.map(heightRow))], trust: .app)
        LoomHostLayout(measurer: FixedMeasurer()).placePage(runtime, in: CGSize(width: 320, height: 480))
        return (runtime, try XCTUnwrap(runtime.lazyForEaches.first))
    }

    func testBatchesOfScatteredEditsMatchOneEditAtATime() throws {
        for seed in 0..<60 {
            var random = SeededGenerator(state: UInt64(seed) &* 0x9e37_79b9_7f4a_7c15 &+ 1)
            var nextID = 140 + random.next(300)
            let (runtime, list) = try heightList(Array(0..<nextID))
            for index in 0..<nextID where random.next(3) == 0 { runtime.realize(list, row: index) }
            var rows = try XCTUnwrap(list.lazyRows).enumerated().map { (id: $0.offset, element: $0.element) }

            var ops: [LoomListOp] = []
            var removed: [(id: Int, element: Element?)] = []
            func remove(at index: Int) {
                removed.append(rows.remove(at: index))
                ops.append(.remove(key: .int(removed[removed.count - 1].id), at: random.next(8) == 0 ? nil : index))
            }
            func insert(at index: Int) {
                let returns = !removed.isEmpty && random.next(3) == 0
                rows.insert(returns ? removed.remove(at: random.next(removed.count)) : (nextID, nil), at: index)
                if !returns { nextID += 1 }
                ops.append(.insert(at: index, record: heightRow(rows[index].id)))
            }
            let limit = rows.count / 2
            while ops.count < limit {
                let start = random.next(rows.count), step = 1 + random.next(12)
                let count = Swift.min(1 + random.next(24), limit - ops.count)
                switch random.next(8) {
                case 0: for i in 0..<count where start - i * step >= 0 { remove(at: start - i * step) }
                case 1: for i in 0..<count where start + i * step < rows.count { remove(at: start + i * step) }
                case 2: for i in 0..<count where start + i * step <= rows.count { insert(at: start + i * step) }
                case 3: for i in 0..<count where start - i * step >= 0 { insert(at: start - i * step) }
                case 4: for _ in 0..<count { remove(at: random.next(rows.count)) }
                case 5: for _ in 0..<count { insert(at: random.next(rows.count + 1)) }
                case 6: for _ in 0..<count { insert(at: start) }
                default:
                    let to = random.next(rows.count)
                    guard to != start else { continue }
                    rows.insert(rows.remove(at: start), at: to)
                    ops.append(.move(key: .int(rows[to].id), to: to, from: start))
                }
            }

            XCTAssertTrue(runtime.applyListOps("rows", ops))
            _ = runtime.flush()
            XCTAssertTrue(list.offsetsValid, "seed \(seed)")
            let elements = try XCTUnwrap(list.lazyRows)
            LoomHostLayout(measurer: FixedMeasurer()).placePage(runtime, in: CGSize(width: 320, height: 480))
            XCTAssertEqual(runtime.value(of: "rows"), .list(rows.map { heightRow($0.id) }), "seed \(seed)")
            let heights = rows.map { CGFloat(20 + $0.id % 7) }
            XCTAssertEqual(list.rowHeights, heights, "seed \(seed)")
            guard elements.count == rows.count, list.rowOffsets.count == rows.count else { return XCTFail("seed \(seed)") }
            var offset: CGFloat = 0
            for (index, row) in rows.enumerated() {
                XCTAssertTrue(elements[index] === row.element, "seed \(seed) row \(index)")
                if let element = row.element { XCTAssertEqual(element.locals.last, .int(index), "seed \(seed)") }
                XCTAssertEqual(list.rowOffsets[index], offset, "seed \(seed) row \(index)")
                offset += heights[index]
            }
        }
    }

    func testScatteredInsertionsStopAtTheCollectionLimit() throws {
        let ids = Array(1...(VM.collectionLimit - 2))
        let (runtime, list) = try heightList(ids)
        XCTAssertTrue(runtime.applyListOps("rows", (0..<4).map { .insert(at: 10 + $0 * 3, record: heightRow(-$0)) }))
        _ = runtime.flush()
        XCTAssertEqual(runtime.value(of: "rows"), .list((ids[..<10] + [0] + ids[10..<12] + [-1] + ids[12...]).map(heightRow)))
        XCTAssertEqual(list.rowCount, VM.collectionLimit)
    }

    func testScatteredEditsOfALongListTakeAboutAsLongAsAPage() throws {
        func seconds(_ edited: [Int]) throws -> Double {
            let (runtime, list) = try heightList(Array(0..<VM.collectionLimit))
            let removals = edited.reversed().map { LoomListOp.remove(key: .int($0), at: $0) }
            let insertions = edited.map { LoomListOp.insert(at: $0, record: heightRow($0)) }
            let started = ProcessInfo.processInfo.systemUptime
            for ops in [removals, insertions] {
                XCTAssertTrue(runtime.applyListOps("rows", ops))
                _ = runtime.flush()
            }
            let elapsed = ProcessInfo.processInfo.systemUptime - started
            XCTAssertTrue(list.offsetsValid)
            return elapsed
        }
        let limit = max(try seconds(Array(0..<(VM.collectionLimit / 4))) * 5, 0.5)
        let scattered = Array(stride(from: 0, to: VM.collectionLimit, by: 4))
        XCTAssertTrue(try (0..<3).contains { _ in try seconds(scattered) < limit }, "slower than \(limit) s")
    }
}
