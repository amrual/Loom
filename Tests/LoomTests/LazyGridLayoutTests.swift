import XCTest
@testable import LoomCore
@testable import LoomCompiler

final class LazyGridLayoutTests: XCTestCase {
    private func runtime(_ source: String, items: [Value]) throws -> (LoomRustSession, LoomHostLayout) {
        let rt = LoomRustSession(document: try LoomCompiler.compile(source))
        rt.set("items", .list(items))
        _ = rt.flush()
        let engine = LoomHostLayout(measurer: FixedMeasurer())
        realiseAll(rt, engine)
        return (rt, engine)
    }

    private func realiseAll(_ rt: LoomRustSession, _ engine: LoomHostLayout) {
        if let fe = rt.lazyForEaches.first { for i in 0..<fe.rowCount { rt.realize(fe, row: i) } }
        _ = rt.flush()
        engine.placePage(rt, in: CGSize(width: 320, height: 480), realizedRowsOnly: true)
    }

    private func forEach(_ rt: LoomRustSession) throws -> Element { try XCTUnwrap(rt.lazyForEaches.first) }

    private func cell(_ id: Int, h: Double = 50, head: Bool = false) -> Value {
        .record(["id": .int(id), "h": .double(h), "head": .bool(head)])
    }

    func testStickyRowsAndHeightHintsTrackSeparatedSnapshotEdits() throws {
        let document = try LoomCompiler.compile("""
        state items = []
        ScrollView {
            List(spacing: 0) {
                for item in items key item.id {
                    Rect().frame(height: item.h).sticky(item.head).section(item.id == 42)
                }
            }
        }
        """)
        let rt = LoomRustSession(document: document, trust: .app)
        rt.rowHeightHint = { _, value in
            guard case let .record(record) = value, let h = record["h"]?.asDouble else { return nil }
            return CGFloat(h)
        }
        let engine = LoomHostLayout(measurer: FixedMeasurer())
        var items = (0..<100).map { cell($0) }
        func update(_ headers: [Int], section: Int) throws {
            rt.set("items", .list(items))
            _ = rt.flush()
            engine.placePage(rt, in: CGSize(width: 320, height: 480), realizedRowsOnly: true)
            let rows = try forEach(rt)
            XCTAssertEqual(rows.sectionRows, (headers + [section]).sorted())
            XCTAssertEqual(rows.rowHeightList, items.indices.map { headers.contains($0) ? 24 : 50 })
        }
        try update([], section: 42)
        items[0] = cell(0, h: 24, head: true)
        items[5] = cell(5, h: 24, head: true)
        try update([0, 5], section: 42)
        items[5] = cell(5)
        items.insert(cell(100, h: 24, head: true), at: 1)
        try update([0, 1], section: 43)
        items[81] = cell(80, h: 24, head: true)
        items.remove(at: 99)
        try update([0, 1, 81], section: 43)
        items[48] = cell(47, h: 24, head: true)
        items[51] = cell(50, h: 24, head: true)
        try update([0, 1, 48, 51, 81], section: 43)
    }

    func testARowMovesOnlyInsideItsSection() throws {
        let rt = LoomRustSession(document: try LoomCompiler.compile("""
        state items = []
        ScrollView {
            LazyGrid(columns: 4) {
                for item in items key item.id { if item.head { Rect().section() } else { Rect() } }.onMove { }
            }
        }
        """))
        rt.set("items", .list((0..<10).map { cell($0, head: $0 == 2 || $0 == 8) }))
        _ = rt.flush()
        let rows = try forEach(rt)
        XCTAssertNil(rows.movableRange(around: 5))
        realiseAll(rt, LoomHostLayout(measurer: FixedMeasurer()))
        XCTAssertEqual([0, 2, 5, 8, 9].map(rows.movableRange), [0...1, nil, 3...7, nil, 9...9])
    }

    func testPaintOnlyPatchDoesNotFollowARecycledGridCell() throws {
        let (rt, engine) = try runtime("""
        state items = []
        ScrollView {
            LazyGrid(columns: 4, spacing: 8, rowSpacing: 12) {
                for item in items key item.id {
                    Rect().frame(height: item.h).background(item.head ? "#DD7722" : "#2266AA")
                }
            }
        }
        """, items: (0..<120).map { cell($0) })
        let rows = try forEach(rt)
        let scroll = try XCTUnwrap(rows.layoutParent?.layoutParent)
        let size = CGSize(width: 320, height: 480)
        rt.unrealize(rows, row: 100)
        _ = rt.flush()
        engine.placePage(rt, in: size, realizedRowsOnly: true)
        let offset = rows.rowOffsets[40] + 7
        scroll.scrollOffset.y = offset
        let first = try XCTUnwrap(rows.lazyRows?[40] ?? nil)
        let background = try XCTUnwrap(first.children.first?.style.background)
        XCTAssertTrue(rt.applyListOps("items", [.patch(key: 40, fields: ["head": true])]))
        XCTAssertFalse(rt.flush().needsLayout)
        XCTAssertNotEqual(first.children.first?.style.background, background)
        rt.unrealize(rows, row: 40)
        let other = try XCTUnwrap(rt.realize(rows, row: 100))
        XCTAssertEqual(rt.rowKey(of: other), .int(100))
        XCTAssertEqual(other.children.first?.style.background, background)
        rt.realize(rows, row: 40)
        _ = rt.flush()
        engine.placePage(rt, in: size, realizedRowsOnly: true)
        XCTAssertEqual(scroll.scrollOffset.y, offset)
    }

    func testParkedLazyRowsSurviveNonStructuralStateChangeAndDiscardOnStructuralChange() throws {
        let source = """
        state items = []
        state columns = 4
        state suffix = "a"
        state extra = false
        state changes = 0
        ScrollView {
            LazyGrid(columns: columns, spacing: 2) {
                for it in items key it.id {
                    VStack {
                        Text("\\(it.id)-\\(suffix)").onChange(of: suffix) { changes += 1 }
                        if extra { Rect().frame(height: 6) }
                    }.frame(height: 30)
                }
            }
        }
        """
        let doc = try LoomCompiler.compile(source)
        let items = (0..<20).map { cell($0) }
        let rt = LoomRustSession(document: doc, initialState: ["items": .list(items)], trust: .app)
        let rows = try forEach(rt)
        let first = try XCTUnwrap(rt.realize(rows, row: 0))
        _ = rt.realize(rows, row: 1)
        _ = rt.flush()
        rt.unrealize(rows, row: 0)
        LoomHostLayout(measurer: FixedMeasurer()).placePage(rt, in: CGSize(width: 320, height: 480), realizedRowsOnly: true)

        rt.set("columns", .int(8))
        rt.set("suffix", .string("b"))
        _ = rt.flush()
        let rebound = try XCTUnwrap(rt.realize(rows, row: 5))
        _ = rt.flush()
        XCTAssertNil(first.parent)
        XCTAssertEqual(rt.rowKey(of: rebound), .int(5))
        XCTAssertEqual(rebound.children.first?.children.first?.style.text, "5-b")
        XCTAssertEqual(rt.value(of: "changes"), .int(1))

        rt.unrealize(rows, row: 5)
        rt.set("extra", .bool(true))
        _ = rt.flush()
        let rebuilt = try XCTUnwrap(rt.realize(rows, row: 6))
        _ = rt.flush()
        XCTAssertFalse(rebuilt === first)
        var rectCount = 0
        rebuilt.forEachDescendant { if $0.kind == .rect { rectCount += 1 } }
        XCTAssertEqual(rectCount, 1)

        final class Env: LoomEnvironment {
            var lang = "en"
            func localized(_ key: String) -> String { "\(key)-\(lang)" }
            func imageSize(_ name: String) -> CGSize? { nil }
        }
        let envSource = """
        state items = []
        state columns = 4
        ScrollView {
            LazyGrid(columns: columns, spacing: 2) {
                for it in items key it.id {
                    Text(l10n("photo"))
                }
            }
        }
        """
        let env = Env()
        let envRt = LoomRustSession(document: try LoomCompiler.compile(envSource), initialState: ["items": .list(items)], trust: .app)
        envRt.environment = env
        let envRows = try forEach(envRt)
        _ = envRt.realize(envRows, row: 0)
        _ = envRt.flush()
        envRt.unrealize(envRows, row: 0)
        envRt.set("columns", .int(6))
        _ = envRt.flush()
        env.lang = "de"
        envRt.refreshEnvironment()
        _ = envRt.flush()
        let localized = try XCTUnwrap(envRt.realize(envRows, row: 3))
        XCTAssertEqual(localized.children.first?.style.text, "photo-de")
    }
}
