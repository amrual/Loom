import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ListMoveAnimationTests: XCTestCase {
    func testAMovedRowFadesWhereAScrollThatKeepsTheOtherRowsPutsIt() throws {
        let page = try openPage("""
        state rows = range(60)
        ScrollView(.vertical) {
            List(spacing: 0) {
                for row in rows key row {
                    ZStack { Rect().fill("#ff0000").frame(width: 40, height: 20) }
                        .frame(width: 100, height: 20).id("row" + str(row))
                }
            }
        }.frame(width: 100, height: 100)
        """, width: 100, height: 100, trust: .app)
        page.structuralAnimation = 0.4
        _ = page.session.request([.string("rowMoves"), .int(1), .null])
        page.scroll(try XCTUnwrap(page.firstScroll()), by: 200)
        let place = try XCTUnwrap(page.pageRect(id: "row12"))
        page.session.animateNextFlush(0.4)
        XCTAssertTrue(page.runtime.applyListOps("rows", [.move(key: .int(12), to: 2)]))
        page.updateNow()
        let start = Date().timeIntervalSince1970
        XCTAssertEqual(page.pageScroll?.scrollOffset.y, 220)
        _ = page.display.advance(to: start + 0.401)
        XCTAssertEqual(page.pageRect(id: "row11")?.maxY, place.minY)
        XCTAssertEqual(page.pageRect(id: "row13")?.minY, place.minY)
        XCTAssertTrue(page.attachmentLayers(id: "row12").isEmpty)
    }
}
