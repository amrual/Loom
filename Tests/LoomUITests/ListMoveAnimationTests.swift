import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ListMoveAnimationTests: XCTestCase {
    private func view(horizontal: Bool = false, backdrop: String? = nil) throws -> LoomMacPageView {
        let page = try openPage("""
        state rows = range(60)
        ScrollView(\(horizontal ? ".horizontal" : ".vertical")) {
            \(horizontal ? "HList" : "List")(spacing: 0) {
                for row in rows key row {
                    ZStack { Rect().fill("#ff0000").frame(width: \(horizontal ? 20 : 40), height: \(horizontal ? 40 : 20)) }
                        .frame(width: \(horizontal ? 20 : 100), height: \(horizontal ? 100 : 20)).id("row" + str(row))
                }
            }
        }.frame(width: 100, height: 100)
        """, width: 100, height: 100, trust: .app)
        page.structuralAnimation = 0.4
        _ = page.session.request([.string("rowMoves"), .int(1), backdrop.map(Value.string) ?? .null])
        return page
    }

    private func move(_ key: Int, to index: Int, in view: LoomMacPageView) -> Double {
        view.session.animateNextFlush(0.4)
        XCTAssertTrue(view.runtime.applyListOps("rows", [.move(key: .int(key), to: index)]))
        view.updateNow()
        return Date().timeIntervalSince1970
    }

    func testARowThatStaysOnTheScreenSlides() throws {
        let page = try view()
        let start = move(3, to: 1, in: page)
        XCTAssertEqual(try XCTUnwrap(page.pageRect(id: "row3")).minY, 60, accuracy: 1)
        _ = page.display.advance(to: start + 0.12)
        let mid = try XCTUnwrap(page.pageRect(id: "row3")).minY
        XCTAssertGreaterThan(mid, 20)
        XCTAssertLessThan(mid, 60)
        _ = page.display.advance(to: start + 0.401)
        XCTAssertEqual(page.pageRect(id: "row3")?.minY, 20)
        XCTAssertEqual(page.pageRect(id: "row1")?.minY, 40)
    }

    func testAMovedRowFadesWhereAScrollThatKeepsTheOtherRowsPutsIt() throws {
        let page = try view()
        page.scroll(try XCTUnwrap(page.firstScroll()), by: 200)
        let place = try XCTUnwrap(page.pageRect(id: "row12"))
        let start = move(12, to: 2, in: page)
        XCTAssertEqual(page.pageScroll?.scrollOffset.y, 220)
        _ = page.display.advance(to: start + 0.401)
        XCTAssertEqual(page.pageRect(id: "row11")?.maxY, place.minY)
        XCTAssertEqual(page.pageRect(id: "row13")?.minY, place.minY)
        XCTAssertTrue(page.attachmentLayers(id: "row12").isEmpty)
    }

    func testAMovedRowOfAHorizontalListIsRaisedToo() throws {
        let page = try view(horizontal: true, backdrop: "card")
        let start = move(3, to: 1, in: page)
        XCTAssertEqual(try XCTUnwrap(page.pageRect(id: "row3")).minX, 60, accuracy: 1)
        _ = page.display.advance(to: start + 0.12)
        let mid = try XCTUnwrap(page.pageRect(id: "row3")).minX
        XCTAssertGreaterThan(mid, 20)
        XCTAssertLessThan(mid, 60)
        _ = page.display.advance(to: start + 0.401)
        XCTAssertEqual(page.pageRect(id: "row3")?.minX, 20)
        XCTAssertEqual(page.pageRect(id: "row1")?.minX, 40)
    }
}
