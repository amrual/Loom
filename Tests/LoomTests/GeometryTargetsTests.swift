import LoomCompiler
import LoomCore
import XCTest

final class GeometryTargetsTests: XCTestCase {
    func testScrollAndGeometryBindingsShareOneTarget() throws {
        let runtime = try loomRuntime("""
        state offset = -1
        state geometry = nil
        state changes = []
        ScrollView(offset: $offset) {
            Text("Content").frame(height: 300)
        }.geometry($geometry).onChange { changes.append(newValue) }
        """)

        let element = try XCTUnwrap(runtime.root)
        XCTAssertTrue(runtime.hasGeometryBindings)
        let engine = LoomHostLayout(measurer: FixedMeasurer())
        let size = CGSize(width: 100, height: 60)
        XCTAssertTrue(engine.placePage(runtime, in: size))
        XCTAssertEqual(runtime.value(of: "geometry"), .null)
        XCTAssertEqual(runtime.value(of: "changes"), .list([]))
        engine.presentsPlacement = true
        for offset in [0, 40, 40] {
            element.scrollOffset.y = CGFloat(offset)
            XCTAssertTrue(engine.placePage(runtime, in: size))
            guard case let .record(box)? = runtime.value(of: "geometry") else { return XCTFail("Missing geometry") }
            XCTAssertEqual(box["y"], .int(offset))
            XCTAssertEqual(runtime.value(of: "offset"), .int(offset))
        }
        XCTAssertEqual(runtime.value(of: "changes"), .list([.int(0), .int(40)]))
    }

    func testBoundFieldUpdatesMatchMountWithoutRegisteringGeometryTwice() throws {
        let document = try LoomCompiler.compile("""
        state draft = ""
        state geometry = nil
        TextField("Message", text: $draft).geometry($geometry)
            .opacity(draft == "" ? 0.5 : 1).scale(draft == "" ? 1 : 1.25)
        """)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        let field = try XCTUnwrap(runtime.root)
        for draft in ["hello", ""] {
            runtime.set("draft", .string(draft))
            _ = runtime.flush()
            let fresh = try XCTUnwrap(LoomHeadlessPage.open(document: document, initialState: ["draft": .string(draft)], trust: .untrusted))
            let mounted = try XCTUnwrap(fresh.root)
            XCTAssertEqual(field.style.text, draft)
            XCTAssertEqual(field.style.opacity, mounted.style.opacity)
            XCTAssertEqual(field.style.scale, mounted.style.scale)
            XCTAssertTrue(runtime.hasGeometryBindings)
            XCTAssertTrue(runtime.root === field)
        }
    }

    func testLazyRowsReportInOrderAndReportAgainWhenRealizedAgain() throws {
        let runtime = try loomRuntime(#"""
        state geometry = nil
        state reports = []
        ScrollView {
            List(spacing: 0) {
                for i in range(10) key i {
                    Text("Item \(i)").frame(height: 20).geometry($geometry).id("item-\(i)").onChange { reports.append(i) }
                }.rowHeight(20)
            }
        }
        """#, trust: .app)
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        let engine = LoomHostLayout(measurer: FixedMeasurer())
        engine.presentsPlacement = true
        let size = CGSize(width: 100, height: 60)

        XCTAssertTrue(list.children.isEmpty)
        XCTAssertEqual(runtime.value(of: "reports"), .list([]))
        XCTAssertNotNil(runtime.realize(list, row: 3))
        let kept = try XCTUnwrap(runtime.realize(list, row: 8))
        _ = runtime.flush()
        XCTAssertTrue(engine.placePage(runtime, in: size, realizedRowsOnly: true))
        XCTAssertEqual(runtime.value(of: "reports"), .list([.int(3), .int(8)]))

        runtime.unrealize(list, row: 3)
        _ = runtime.flush()
        XCTAssertTrue(engine.placePage(runtime, in: size, realizedRowsOnly: true))
        XCTAssertNil(list.lazyRows?[3])
        XCTAssertTrue(list.lazyRows?[8] === kept)
        XCTAssertEqual(runtime.value(of: "reports"), .list([.int(3), .int(8)]))

        XCTAssertNotNil(runtime.realize(list, row: 3))
        _ = runtime.flush()
        XCTAssertTrue(engine.placePage(runtime, in: size, realizedRowsOnly: true))
        XCTAssertTrue(list.lazyRows?[8] === kept)
        XCTAssertEqual(runtime.value(of: "reports"), .list([.int(3), .int(8), .int(3)]))
    }
}
