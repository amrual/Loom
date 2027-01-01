import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class DocumentScrollStateTests: XCTestCase {

    func testDocumentsWithoutBindingsPublishNothing() throws {
        let view = try openPage("""
        state y = 0
        ScrollView { VStack { for i in range(40) { Text("\\(i)").frame(height: 40) } } }.id("s")
        """)
        XCTAssertFalse(view.runtime.hasGeometryBindings)
        let scroll = try XCTUnwrap(view.element(id: "s"))
        view.scroll(scroll, toOffset: 120, animated: false)
        XCTAssertEqual(scroll.scrollOffset.y, 120)
        XCTAssertEqual(slot(view, "y").asDouble, 0)
    }

    func testGeometryThatOscillatesSettles() throws {
        let view = try openPage("""
        state size = ["width": 0, "height": 0]
        state widths = []
        HStack {
            Rect().frame(width: size.width == 100 ? 200 : 100, height: 10).geometry($size).onChange { widths.append(newValue.width) }
            Spacer()
        }
        """)
        for _ in 0..<3 {
            RunLoop.current.run(mode: .default, before: Date(timeIntervalSinceNow: 0.01))
            view.updateNow()
        }
        XCTAssertEqual(slot(view, "widths"), .list([.int(100), .int(200)]))
        XCTAssertEqual(field(view, "size", "width"), 200)
        XCTAssertFalse(view.runtime.hasPendingChanges)
    }

    func testGeometryInLazyRowsRealisedLater() throws {
        let view = try openPage("""
        state rows = map(range(200), i => ["id": i + 1])
        state last = ["width": 0, "height": 0]
        state seen = []
        ScrollView {
            List { for r in rows key r.id {
                Text("Row \\(r.id)").frame(height: 30 + (r.id == 150 ? 20 : 0)).fillWidth().geometry($last)
                    .id("r-\\(r.id)").onChange { seen.append(r.id) }
            } }
        }.id("s")
        """)
        let scroll = try XCTUnwrap(view.element(id: "s"))
        XCTAssertEqual(field(view, "last", "height"), 30)
        XCTAssertFalse(try XCTUnwrap(slot(view, "seen").asList).contains(.int(150)))
        view.scroll(scroll, toOffset: 149 * 30, animated: false)
        view.updateNow()
        XCTAssertNotNil(view.element(id: "r-150"))
        let seen = try XCTUnwrap(slot(view, "seen").asList)
        XCTAssertGreaterThan(Set(seen).count, 1)
        XCTAssertTrue(seen.contains(.int(150)))
    }
}
