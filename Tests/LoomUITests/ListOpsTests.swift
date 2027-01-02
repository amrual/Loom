import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ListOpsTests: XCTestCase {
    private struct SimpleRNG {
        var state: UInt64
        mutating func next() -> UInt64 {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return state
        }
        mutating func int(_ bound: Int) -> Int {
            guard bound > 0 else { return 0 }
            return Int(next() % UInt64(bound))
        }
        mutating func bool(_ percent: Int = 50) -> Bool {
            int(100) < percent
        }
    }

    private struct Item: Equatable {
        let id: Int
        var sortKey: Int
        var title: String
        var badge: String
        var height: Double
        var sticky: Bool

        var value: Value {
            .record([
                "id": .string("k\(id)"),
                "title": .string(title),
                "badge": .string(badge),
                "height": .double(height),
                "sticky": .bool(sticky),
                "next": .string(""),
            ])
        }
    }

    private func snapshot(_ e: Element) -> String {
        var out = "\(e.kind):\(e.style.id):\(e.style.text):\(Int(round(e.frame.minX))),\(Int(round(e.frame.minY))),\(Int(round(e.frame.width))),\(Int(round(e.frame.height)))"
        if e.isLazy {
            let ordered = (e.lazyRows ?? []).enumerated().compactMap { i, r in r.map { (i, $0) } }
            out += "[lazy:\(e.rowCount):\(Int(round(e.totalHeight)))|" + ordered.map { "\($0.0)=\(snapshot($0.1))" }.joined(separator: ";") + "]"
        } else if !e.children.isEmpty {
            out += "(" + e.children.map(snapshot).joined(separator: ",") + ")"
        }
        return out
    }

    private func first(_ kind: NodeKind, in root: Element) -> Element? {
        if root.kind == kind { return root }
        for child in root.children {
            if let match = first(kind, in: child) { return match }
        }
        return nil
    }

    private func makeView(_ source: String, initial: [String: Value], width: CGFloat = 400, height: CGFloat = 600, trust: LoomTrust = .untrusted) throws -> LoomMacPageView {
        let doc = try LoomCompiler.compile(source)
        let view = openPage(document: doc, initialState: initial, trust: trust)
        view.frame = NSRect(x: 0, y: 0, width: width, height: height)
        view.updateNow()
        return view
    }

    func testOpsVsFullSetEquivalenceLazyAndAnchored() throws {
        for (anchor, spacing) in [("", 0), ("", 4), ("bottom", 0)] {
            let anchorMod = anchor.isEmpty ? "" : ".anchor(.bottom)"
            let src = try Self.fixture("list-ops-anchored").replacingOccurrences(of: "__anchorMod__", with: String(describing: anchorMod)).replacingOccurrences(of: "__spacing__", with: String(describing: spacing))
            var rng = SimpleRNG(state: 0x1234ABCD ^ UInt64(spacing * 17 + anchor.count))
            var nextId = 1
            func makeItem(_ sortKey: Int) -> Item {
                let id = nextId
                nextId += 1
                return Item(id: id, sortKey: sortKey, title: "Row \(id)", badge: rng.bool(40) ? "\(rng.int(20))" : "", height: Double([36, 44, 60, 70, 92][rng.int(5)]), sticky: anchor.isEmpty && rng.bool(10))
            }
            var current = (0..<80).map { makeItem(1000 - $0 * 10) }
            let initialVals = Value.list(current.map(\.value))
            let opsView = try makeView(src, initial: ["items": initialVals])
            let fullView = try makeView(src, initial: ["items": initialVals])

            for step in 0..<180 {
                if rng.bool(35), let s1 = first(.scroll, in: opsView.runtime.root), let s2 = first(.scroll, in: fullView.runtime.root) {
                    let dy = CGFloat(rng.int(600) - 250)
                    opsView.scroll(s1, by: dy)
                    fullView.scroll(s2, by: dy)
                    opsView.updateNow()
                    fullView.updateNow()
                }
                var next = current
                var ops: [LoomListOp] = []
                func insert(_ item: Item, at index: Int) {
                    next.insert(item, at: index)
                    ops.append(.insert(at: index, record: item.value))
                }
                func remove(at index: Int) {
                    ops.append(.remove(key: .string("k\(next.remove(at: index).id)"), at: index))
                }
                func patch(_ fields: [String], at index: Int) {
                    guard case let .record(record) = next[index].value else { return XCTFail("a row without a record") }
                    let changed = Dictionary(uniqueKeysWithValues: fields.map { ($0, record[$0] ?? .null) })
                    ops.append(.patch(key: .string("k\(next[index].id)"), fields: changed, at: index))
                }
                let opKind = rng.int(6)
                switch opKind {
                case 0:
                    let at = rng.int(next.count + 1)
                    insert(makeItem(rng.int(1200)), at: at)
                case 1 where next.count > 1:
                    remove(at: rng.int(next.count))
                case 2 where !next.isEmpty:
                    let idx = rng.int(next.count)
                    next[idx].badge = rng.bool(50) ? "\(rng.int(99))" : ""
                    if rng.bool(30) { next[idx].height = Double([44, 70, 96][rng.int(3)]) }
                    patch(["badge", "height"], at: idx)
                case 3 where next.count > 2:
                    let a = rng.int(next.count)
                    let b = rng.int(next.count)
                    var moved = next.remove(at: a)
                    moved.badge = "\(step)"
                    next.insert(moved, at: b)
                    ops.append(.move(key: .string("k\(moved.id)"), to: b, from: a))
                    patch(["badge"], at: b)
                case 4:
                    let k = min(4, next.count)
                    for _ in 0..<k where !next.isEmpty { remove(at: rng.int(next.count)) }
                    for _ in 0..<3 {
                        let item = makeItem(rng.int(1200))
                        insert(item, at: rng.int(next.count + 1))
                    }
                default:
                    if !next.isEmpty {
                        let idx = rng.int(next.count)
                        next[idx].title = "Edited \(step)"
                        patch(["title"], at: idx)
                    }
                }
                if next != current {
                    XCTAssertTrue(opsView.runtime.applyListOps("items", ops))
                }
                fullView.runtime.set("items", .list(next.map(\.value)))
                opsView.updateNow()
                fullView.updateNow()
                XCTAssertTrue(adoptPlacedRows(opsView)); XCTAssertTrue(adoptPlacedRows(fullView))
                XCTAssertEqual(opsView.runtime.value(of: "items"), fullView.runtime.value(of: "items"), "step \(step) value mismatch")
                let fe1 = try XCTUnwrap(first(.forEach, in: opsView.runtime.root))
                let fe2 = try XCTUnwrap(first(.forEach, in: fullView.runtime.root))
                let sc1 = try XCTUnwrap(first(.scroll, in: opsView.runtime.root))
                let sc2 = try XCTUnwrap(first(.scroll, in: fullView.runtime.root))
                XCTAssertEqual(fe1.rowCount, fe2.rowCount, "step \(step) count mismatch")
                XCTAssertEqual(fe1.totalHeight, fe2.totalHeight, accuracy: 0.5, "step \(step) totalHeight mismatch")
                XCTAssertEqual(sc1.scrollOffset.y, sc2.scrollOffset.y, accuracy: 0.5, "step \(step) scrollOffset mismatch")
                let expectedSticky = next.enumerated().compactMap { $0.element.sticky ? $0.offset : nil }
                if anchor.isEmpty {
                    XCTAssertEqual(try opsView.runtime.headers(fe1).sticky ?? [], expectedSticky, "step \(step) sticky ground-truth mismatch")
                    XCTAssertEqual(fe1.sectionRows ?? [], expectedSticky, "step \(step) section ground-truth mismatch")
                }
                XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root), "step \(step) tree mismatch")
                current = next
            }
        }
    }

    func testFieldLevelLocalDirtinessE208() throws {
        let src = try Self.fixture("list-ops-local-field")
        let initial: [Value] = (0..<20).map { i in
            .record([
                "id": .string("r\(i)"),
                "title": .string("Title \(i)"),
                "date": .string("12:0\(i % 10)"),
                "preview": .string("Preview \(i)"),
                "sender": .string("Sender \(i)"),
                "badge": .string("1"),
                "muted": .bool(false),
                "extra1": .string("a"),
                "extra2": .string("b"),
                "extra3": .string("c"),
            ])
        }
        let view = try makeView(src, initial: ["rows": .list(initial)])
        let evalsBefore = view.runtime.stats.evaluations

        XCTAssertTrue(view.runtime.applyListOps("rows", [.patch(key: .string("r0"), fields: ["badge": .string("42")], at: 0)]))
        _ = view.runtime.flush()
        let evalsAfterBadge = view.runtime.stats.evaluations - evalsBefore
        XCTAssertLessThanOrEqual(evalsAfterBadge, 3, "field patch evaluated too many expressions: \(evalsAfterBadge)")

        let row0 = try XCTUnwrap(view.element(id: "r0"))
        let tapAction = try XCTUnwrap(row0.style.onTap)
        view.runtime.perform(action: tapAction, on: row0)
        XCTAssertEqual(view.runtime.value(of: "tapped"), .string("42"))

        let evalsBeforeMuted = view.runtime.stats.evaluations
        XCTAssertTrue(view.runtime.applyListOps("rows", [.patch(key: .string("r0"), fields: ["muted": .bool(true)], at: 0)]))
        _ = view.runtime.flush()
        let evalsAfterMuted = view.runtime.stats.evaluations - evalsBeforeMuted
        XCTAssertLessThanOrEqual(evalsAfterMuted, 5, "bind cascade evaluated too many expressions: \(evalsAfterMuted)")
        view.updateNow(); XCTAssertEqual(try XCTUnwrap(view.element(id: "r0")).style.opacity, 0.5, accuracy: 0.001)
    }

    func testScrollBetweenOpsAndFlushRealizesConsistentRows() throws {
        let src = try Self.fixture("list-ops-realize")
        func rec(_ i: Int) -> Value { .record(["id": .string("r\(i)"), "title": .string("t\(i)")]) }
        var current = (0..<300).map { $0 }
        let opsView = try makeView(src, initial: ["rows": .list(current.map(rec))])
        let fullView = try makeView(src, initial: ["rows": .list(current.map(rec))])
        var rng = SimpleRNG(state: 0x5EED)
        for step in 0..<40 {
            var next = current
            var ops: [LoomListOp] = []
            for _ in 0..<3 {
                let at = rng.int(min(40, next.count))
                ops.append(.remove(key: .string("r\(next.remove(at: at))"), at: at))
            }
            let at = rng.int(20)
            next.insert(1000 + step, at: at)
            ops.append(.insert(at: at, record: rec(1000 + step)))
            let from = rng.int(next.count)
            let moved = next.remove(at: from)
            next.insert(moved, at: 0)
            ops.append(.move(key: .string("r\(moved)"), to: 0, from: from))
            XCTAssertTrue(opsView.runtime.applyListOps("rows", ops))
            fullView.runtime.set("rows", .list(next.map(rec)))
            let fe1 = try XCTUnwrap(first(.forEach, in: opsView.runtime.root))
            let fe2 = try XCTUnwrap(first(.forEach, in: fullView.runtime.root))
            let unrealized = (fe1.lazyRows ?? []).enumerated().filter { $0.element == nil && $0.offset < 80 }.map(\.offset)
            for i in unrealized.prefix(4) {
                let row = opsView.runtime.realize(fe1, row: i)
                _ = fullView.runtime.realize(fe2, row: i)
                if let row { XCTAssertEqual(opsView.runtime.rowKey(of: row), .string("r\(current[i])"), "step \(step) realized \(i) before the flush") }
            }
            let s1 = try XCTUnwrap(first(.scroll, in: opsView.runtime.root))
            let s2 = try XCTUnwrap(first(.scroll, in: fullView.runtime.root))
            let dy = CGFloat(rng.int(900) - 300)
            opsView.scroll(s1, by: dy)
            fullView.scroll(s2, by: dy)
            opsView.updateNow()
            fullView.updateNow()
            let fe = try XCTUnwrap(first(.forEach, in: opsView.runtime.root))
            for (i, row) in (fe.lazyRows ?? []).enumerated() {
                guard let row else { continue }
                XCTAssertEqual(opsView.runtime.rowKey(of: row), .string("r\(next[i])"), "step \(step) row \(i)")
            }
            XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root), "step \(step) tree mismatch")
            current = next
        }
    }

    func testDefaultListOpsEnabled() {
        if ProcessInfo.processInfo.environment["TG_LOOM_LIST_OPS"] != "0" {
            XCTAssertTrue(LoomListOps.enabled)
        }
    }

    private func runOffMain(_ queue: DispatchQueue, _ body: @escaping () -> Void) {
        let done = DispatchSemaphore(value: 0)
        var onMain = true
        queue.async {
            onMain = Thread.isMainThread
            body()
            done.signal()
        }
        done.wait()
        XCTAssertFalse(onMain)
    }

    private func drainMain(after queue: DispatchQueue) {
        queue.sync {}
        awaitMain()
    }

    private func deliverSymmetric(on queue: DispatchQueue, ops: @escaping () -> Void, full: @escaping () -> Void) {
        runOffMain(queue) { ops() }
        DispatchQueue.main.async { full() }
        awaitMain()
    }

    private func forceListOps() {
        let saved = LoomListOps.enabled
        addTeardownBlock { LoomListOps.enabled = saved }
        LoomListOps.enabled = true
    }

    func testGenericOffMainPropertyDirectAndAnchoredLists() throws {
        forceListOps()

        let bgQueue = DispatchQueue(label: "loom.test.offmain.direct")
        for (anchor, spacing) in [("", 0), ("", 4), ("bottom", 0)] {
            let anchorMod = anchor.isEmpty ? "" : ".anchor(.bottom)"
            let src = try Self.fixture("list-ops-off-main-anchored").replacingOccurrences(of: "__anchorMod__", with: String(describing: anchorMod)).replacingOccurrences(of: "__spacing__", with: String(describing: spacing))
            let decl = LoomLibrary(name: "testOffMain", summary: "", functions: [
                LoomFunction("items", kind: .source, summary: ""),
            ])
            let doc = try LoomCompiler.compile(src, libraries: LoomLibraries([decl]))

            var opsEmit: ((Value) -> Void)?
            var fullEmit: ((Value) -> Void)?
            let opsLibs = LoomLibraries([decl])
            opsLibs.implementSource("testOffMain.items") { _, _, update in
                opsEmit = update
                return { opsEmit = nil }
            }
            let fullLibs = LoomLibraries([decl])
            fullLibs.implementSource("testOffMain.items") { _, _, update in
                fullEmit = update
                return { fullEmit = nil }
            }

            var opsCtx = LoomUIContext(theme: .light, localize: { $0 })
            opsCtx.libraries = opsLibs
            var fullCtx = LoomUIContext(theme: .light, localize: { $0 })
            fullCtx.libraries = fullLibs
            let opsView = openPage(document: doc, context: opsCtx, frame: NSRect(x: 0, y: 0, width: 400, height: 600), startsSources: true)
            let fullView = openPage(document: doc, context: fullCtx, frame: NSRect(x: 0, y: 0, width: 400, height: 600), startsSources: true)
            opsView.updateNow()
            fullView.updateNow()

            var rng = SimpleRNG(state: 0xBEEF0001 ^ UInt64(spacing * 31 + anchor.count * 7))
            var nextId = 1
            func makeItem() -> Item {
                let id = nextId
                nextId += 1
                return Item(id: id, sortKey: rng.int(1000), title: "R\(id)", badge: rng.bool(40) ? "\(rng.int(30))" : "", height: Double([34, 44, 62, 84][rng.int(4)]), sticky: anchor.isEmpty && rng.bool(10))
            }
            var current = (0..<60).map { _ in makeItem() }
            let seedVal = Value.list(current.map(\.value))
            deliverSymmetric(on: bgQueue, ops: { opsEmit?(seedVal) }, full: { fullEmit?(seedVal) })
            opsView.updateNow()
            fullView.updateNow()

            for step in 0..<140 {
                if rng.bool(35), let s1 = first(.scroll, in: opsView.runtime.root), let s2 = first(.scroll, in: fullView.runtime.root) {
                    let dy = CGFloat(rng.int(500) - 220)
                    opsView.scroll(s1, by: dy)
                    fullView.scroll(s2, by: dy)
                    opsView.updateNow()
                    fullView.updateNow()
                }
                var next = current
                var overrideValue: Value? = nil
                let kind = rng.int(10)
                switch kind {
                case 0:
                    next.insert(makeItem(), at: rng.int(next.count + 1))
                case 1 where !next.isEmpty:
                    next.remove(at: rng.int(next.count))
                case 2 where !next.isEmpty:
                    let i = rng.int(next.count)
                    next[i].badge = rng.bool(50) ? "\(rng.int(99))" : ""
                    if rng.bool(35) { next[i].height = Double([36, 52, 90][rng.int(3)]) }
                    if anchor.isEmpty && rng.bool(25) { next[i].sticky.toggle() }
                case 3 where next.count > 2:
                    let a = rng.int(next.count)
                    let b = rng.int(next.count)
                    var moved = next.remove(at: a)
                    moved.title = "M\(step)"
                    next.insert(moved, at: b)
                case 4:
                    let k = min(4, next.count)
                    for _ in 0..<k where !next.isEmpty { next.remove(at: rng.int(next.count)) }
                    for _ in 0..<3 { next.insert(makeItem(), at: rng.int(next.count + 1)) }
                case 5:
                    break
                case 6 where next.count > 4:
                    next = (0..<max(8, next.count)).map { _ in makeItem() }
                case 7:
                    if next.isEmpty {
                        next = (0..<25).map { _ in makeItem() }
                    } else {
                        next.removeAll()
                    }
                case 8 where !next.isEmpty:
                    var vals = next.map(\.value)
                    let idx = rng.int(vals.count)
                    if case var .record(rec) = vals[idx] {
                        rec["extraShapeField"] = .int(step)
                        vals[idx] = .record(rec)
                    }
                    overrideValue = .list(vals)
                default:
                    if next.count >= 2 {
                        var vals = next.map(\.value)
                        vals[0] = vals[1]
                        overrideValue = .list(vals)
                    }
                }

                let published = overrideValue ?? .list(next.map(\.value))
                deliverSymmetric(on: bgQueue, ops: { opsEmit?(published) }, full: { fullEmit?(published) })
                if rng.bool(20), let s1 = first(.scroll, in: opsView.runtime.root), let s2 = first(.scroll, in: fullView.runtime.root) {
                    let dy = CGFloat(rng.int(400) - 200)
                    opsView.scroll(s1, by: dy)
                    fullView.scroll(s2, by: dy)
                }
                opsView.updateNow()
                fullView.updateNow()
                XCTAssertTrue(adoptPlacedRows(opsView)); XCTAssertTrue(adoptPlacedRows(fullView))
                XCTAssertEqual(opsView.runtime.value(of: "items"), fullView.runtime.value(of: "items"), "anchor=\(anchor) spacing=\(spacing) step=\(step) value mismatch")
                let fe1 = try XCTUnwrap(first(.forEach, in: opsView.runtime.root))
                let fe2 = try XCTUnwrap(first(.forEach, in: fullView.runtime.root))
                let sc1 = try XCTUnwrap(first(.scroll, in: opsView.runtime.root))
                let sc2 = try XCTUnwrap(first(.scroll, in: fullView.runtime.root))
                XCTAssertEqual(fe1.rowCount, fe2.rowCount, "anchor=\(anchor) step=\(step) rowCount")
                XCTAssertEqual(fe1.totalHeight, fe2.totalHeight, accuracy: 0.5, "anchor=\(anchor) step=\(step) totalHeight")
                XCTAssertEqual(sc1.scrollOffset.y, sc2.scrollOffset.y, accuracy: 0.5, "anchor=\(anchor) step=\(step) scrollOffset")
                let expectedSticky = (published.asList ?? []).enumerated().compactMap { i, v -> Int? in
                    if case let .record(r) = v, r["sticky"] == .bool(true) { return i }
                    return nil
                }
                XCTAssertEqual(try opsView.runtime.headers(fe1).sticky ?? [], expectedSticky, "anchor=\(anchor) step=\(step) ops stickyRows")
                XCTAssertEqual(try fullView.runtime.headers(fe2).sticky ?? [], expectedSticky, "anchor=\(anchor) step=\(step) full stickyRows")
                XCTAssertEqual(fe1.sectionRows ?? [], fe2.sectionRows ?? [], "anchor=\(anchor) step=\(step) sectionRows")
                XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root), "anchor=\(anchor) step=\(step) tree")

                if overrideValue == nil {
                    current = next
                } else {
                    let reset = (0..<40).map { _ in makeItem() }
                    current = reset
                    let rv = Value.list(reset.map(\.value))
                    deliverSymmetric(on: bgQueue, ops: { opsEmit?(rv) }, full: { fullEmit?(rv) })
                    opsView.updateNow()
                    fullView.updateNow()
                }
            }
        }
    }

    func testGenericOffMainRecordFieldsNestedKeyAndLazyGridProperty() throws {
        forceListOps()

        let bgQueue = DispatchQueue(label: "loom.test.offmain.grid")
        let src = try Self.fixture("list-ops-off-main-grid")
        let doc = try LoomCompiler.compile(src)

        struct GridItem {
            let id: String
            var title: String
            var header: Bool
            var value: Value {
                .record([
                    "meta": .record(["id": .string(id)]),
                    "title": .string(title),
                    "header": .bool(header),
                ])
            }
        }

        var rng = SimpleRNG(state: 0xFACE9876)
        var nextId = 1
        func makeGridItem(header: Bool? = nil) -> GridItem {
            let id = "g\(nextId)"
            nextId += 1
            return GridItem(id: id, title: "Cell \(nextId)", header: header ?? rng.bool(15))
        }

        var headerText = "H0"
        var editing = false
        var current = (0..<45).map { i in makeGridItem(header: i % 10 == 0) }
        func pack(_ list: [Value]? = nil, extraOuter: Bool = false) -> Value {
            var dict: [String: Value] = [
                "header": .string(headerText),
                "editing": .bool(editing),
                "items": .list(list ?? current.map(\.value)),
            ]
            if extraOuter { dict["extra"] = .bool(true) }
            return .record(dict)
        }

        let opsView = try makeView(src, initial: ["data": pack()])
        let fullView = try makeView(src, initial: ["data": pack()])

        for step in 0..<120 {
            if rng.bool(35), let s1 = first(.scroll, in: opsView.runtime.root), let s2 = first(.scroll, in: fullView.runtime.root) {
                let dy = CGFloat(rng.int(400) - 180)
                opsView.scroll(s1, by: dy)
                fullView.scroll(s2, by: dy)
                opsView.updateNow()
                fullView.updateNow()
            }
            var extraOuter = false
            switch rng.int(8) {
            case 0:
                headerText = "H\(step)"
                editing.toggle()
            case 1:
                current.insert(makeGridItem(), at: rng.int(current.count + 1))
                if rng.bool(40) { headerText = "H\(step)" }
            case 2 where !current.isEmpty:
                current.remove(at: rng.int(current.count))
            case 3 where !current.isEmpty:
                let i = rng.int(current.count)
                current[i].title = "U\(step)"
                if rng.bool(45) { current[i].header.toggle() }
            case 4 where current.count > 2:
                let a = rng.int(current.count)
                let b = rng.int(current.count)
                current.insert(current.remove(at: a), at: b)
            case 5:
                current = (0..<30).map { i in makeGridItem(header: i % 7 == 0) }
            case 6:
                extraOuter = true
            default:
                if !current.isEmpty {
                    let i = rng.int(current.count)
                    current[i].header.toggle()
                    editing.toggle()
                }
            }
            let payload = pack(extraOuter: extraOuter)
            deliverSymmetric(on: bgQueue, ops: { opsView.publish("data", payload) }, full: { fullView.runtime.set("data", payload) })
            opsView.updateNow()
            fullView.updateNow()

            XCTAssertEqual(opsView.runtime.value(of: "data"), fullView.runtime.value(of: "data"), "grid step \(step) value")
            let fe1 = try XCTUnwrap(first(.forEach, in: opsView.runtime.root))
            let fe2 = try XCTUnwrap(first(.forEach, in: fullView.runtime.root))
            let sc1 = try XCTUnwrap(first(.scroll, in: opsView.runtime.root))
            let sc2 = try XCTUnwrap(first(.scroll, in: fullView.runtime.root))
            XCTAssertEqual(fe1.rowCount, fe2.rowCount, "grid step \(step) count")
            XCTAssertEqual(fe1.totalHeight, fe2.totalHeight, accuracy: 0.5, "grid step \(step) height")
            XCTAssertEqual(sc1.scrollOffset.y, sc2.scrollOffset.y, accuracy: 0.5, "grid step \(step) offset")
            XCTAssertEqual(fe1.sectionRows ?? [], fe2.sectionRows ?? [], "grid step \(step) sections")
            XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root), "grid step \(step) tree")
        }
    }

    func testGenericOffMainCompoundKeyInterleavedMainAndDisabledToggle() throws {
        forceListOps()

        let bgQueue = DispatchQueue(label: "loom.test.offmain.interleaved")
        let src = """
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for row in rows key row.kind + ":" + row.id {
                    Text(row.title).frame(height: 40).fillWidth().id(row.kind + ":" + row.id)
                }
            }
        }.fillHeight()
        """
        func makeRec(_ kind: String, _ id: Int, _ title: String) -> Value {
            .record(["kind": .string(kind), "id": .string("\(id)"), "title": .string(title)])
        }
        let initial = (0..<20).map { makeRec($0 % 2 == 0 ? "a" : "b", $0, "T\($0)") }
        let opsView = try makeView(src, initial: ["rows": .list(initial)])
        let fullView = try makeView(src, initial: ["rows": .list(initial)])

        var step1 = initial
        step1[2] = makeRec("a", 2, "Edited2")
        var step2 = step1
        step2.insert(makeRec("c", 99, "Inserted"), at: 1)
        var step3 = step2
        step3.remove(at: 5)

        runOffMain(bgQueue) {
            opsView.publish("rows", .list(step1))
            opsView.publish("rows", .list(step2))
        }
        let mainOverride = [makeRec("m", 1, "Main1"), makeRec("m", 2, "Main2")]
        opsView.runtime.set("rows", .list(mainOverride))
        fullView.runtime.set("rows", .list(mainOverride))
        opsView.updateNow()
        fullView.updateNow()
        deliverSymmetric(on: bgQueue, ops: { opsView.publish("rows", .list(step3)) }, full: { fullView.runtime.set("rows", .list(step3)) })
        opsView.updateNow()
        fullView.updateNow()

        XCTAssertEqual(opsView.runtime.value(of: "rows"), fullView.runtime.value(of: "rows"))
        XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root))

        LoomListOps.enabled = false
        var step4 = step3
        step4[0] = makeRec("a", 0, "DisabledOpsEdit")
        deliverSymmetric(on: bgQueue, ops: { opsView.publish("rows", .list(step4)) }, full: { fullView.runtime.set("rows", .list(step4)) })
        opsView.updateNow()
        fullView.updateNow()
        XCTAssertEqual(opsView.runtime.value(of: "rows"), fullView.runtime.value(of: "rows"))
        XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root))

        LoomListOps.enabled = true
        var step5 = step4
        step5[1] = makeRec("c", 99, "ReEnabledOpsEdit")
        deliverSymmetric(on: bgQueue, ops: { opsView.publish("rows", .list(step5)) }, full: { fullView.runtime.set("rows", .list(step5)) })
        opsView.updateNow()
        fullView.updateNow()
        XCTAssertEqual(opsView.runtime.value(of: "rows"), fullView.runtime.value(of: "rows"))
        XCTAssertEqual(snapshot(opsView.runtime.root), snapshot(fullView.runtime.root))
    }

    func testGenericOffMain5000RowSinglePatchMainWork() throws {
        forceListOps()

        let bgQueue = DispatchQueue(label: "loom.test.offmain.5000")
        let src = """
        state data = ["ready": false, "items": []]
        ScrollView {
            List(spacing: 0) {
                for row in data.items key row.id {
                    HStack(spacing: 4) {
                        Text(row.title)
                        Text(row.badge)
                    }.frame(height: 50).fillWidth().id(row.id)
                }
            }
        }.fillHeight()
        """
        let view = try openPage(src, width: 400, height: 600)
        view.updateNow()

        var rows: [Value] = (0..<5000).map { i in
            .record(["id": .string("r\(i)"), "title": .string("Row \(i)"), "badge": .string("")])
        }
        let initial = Value.record(["ready": .bool(true), "items": .list(rows)])
        runOffMain(bgQueue) { view.publish("data", initial) }
        drainMain(after: bgQueue)
        view.updateNow()

        rows[1] = .record(["id": .string("r1"), "title": .string("Row 1"), "badge": .string("99")])
        let updated = Value.record(["ready": .bool(true), "items": .list(rows)])
        let evalsBefore = view.runtime.stats.evaluations
        runOffMain(bgQueue) { view.publish("data", updated) }
        drainMain(after: bgQueue)
        view.updateNow()
        let evalsDelta = view.runtime.stats.evaluations - evalsBefore

        XCTAssertLessThanOrEqual(evalsDelta, 6)
        XCTAssertEqual(view.runtime.value(of: "data"), updated)
        XCTAssertTrue(adoptPlacedRows(view))
        let texts = try XCTUnwrap(view.runtime.root.descendant(id: "r1")).children.map(\.style.text)
        XCTAssertEqual(texts, ["Row 1", "99"])
    }

    func testOffMainPublishQueuedAcrossRuntimeReplacementReachesNewRuntime() throws {
        forceListOps()
        let src = """
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for row in rows key row.id {
                    Text(row.title).frame(height: 30).fillWidth().id(row.id)
                }
            }
        }.fillHeight()
        """
        func rows(_ tag: String) -> Value {
            .list((0..<40).map { .record(["id": .string("r\($0)"), "title": .string("\(tag)\($0)")]) })
        }
        let view = try makeView(src, initial: [:])
        let bgQueue = DispatchQueue(label: "loom.listops.replacement")
        runOffMain(bgQueue) { view.publish("rows", rows("a")) }
        drainMain(after: bgQueue)
        XCTAssertEqual(view.runtime.value(of: "rows"), rows("a"))

        let retired = view.runtime
        runOffMain(bgQueue) { view.publish("rows", rows("b")) }
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile("state extra = 0\n" + src))
        XCTAssertFalse(retired === view.runtime)
        drainMain(after: bgQueue)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "rows"), rows("b"))
        XCTAssertEqual(view.element(id: "r3")?.style.text, "b3")

        runOffMain(bgQueue) { view.publish("rows", rows("c")) }
        drainMain(after: bgQueue)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "rows"), rows("c"))
    }

    func testOffMainSourceValueQueuedBeforeCancelIsDropped() throws {
        forceListOps()
        let src = """
        import testCancel
        state items = [] from testCancel.items()
        ScrollView {
            List(spacing: 0) {
                for row in items key row.id {
                    Text(row.title).frame(height: 30).fillWidth().id(row.id)
                }
            }
        }.fillHeight()
        """
        let decl = LoomLibrary(name: "testCancel", summary: "", functions: [LoomFunction("items", kind: .source, summary: "")])
        let doc = try LoomCompiler.compile(src, libraries: LoomLibraries([decl]))
        var emit: ((Value) -> Void)?
        let libraries = LoomLibraries([decl])
        libraries.implementSource("testCancel.items") { _, _, update in
            emit = update
            return { emit = nil }
        }
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = libraries
        let view = openPage(document: doc, context: context, frame: NSRect(x: 0, y: 0, width: 400, height: 600), startsSources: true)
        view.updateNow()
        func rows(_ tag: String) -> Value {
            .list((0..<30).map { .record(["id": .string("r\($0)"), "title": .string("\(tag)\($0)")]) })
        }
        let bgQueue = DispatchQueue(label: "loom.listops.cancel")
        let live = try XCTUnwrap(emit)
        runOffMain(bgQueue) { live(rows("a")) }
        drainMain(after: bgQueue)
        XCTAssertEqual(view.runtime.value(of: "items"), rows("a"))

        runOffMain(bgQueue) { live(rows("b")) }
        view.runtime.stopSources()
        drainMain(after: bgQueue)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "items"), rows("a"))
        XCTAssertEqual(view.element(id: "r3")?.style.text, "a3")
    }
}
