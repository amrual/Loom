import LoomCompiler
import LoomCore
import XCTest
@testable import LoomUI

final class RevealAlignmentTests: XCTestCase {
    func testOnlyARowOutOfSightNeedsAScroll() throws {
        let document = try LoomCompiler.compile(#"""
        state gone = -1
        VStack(spacing: 0) {
            Rect().frame(width: 200, height: 40)
            ScrollView {
                VStack(spacing: 0) { for n in range(20) key n { Rect().frame(width: 200, height: 30).hidden(n == gone).id("row-\(n)") } }
            }.frame(height: 100).id("scroll")
        }
        """#)
        let page = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .app))
        let handle = try XCTUnwrap(page.pageSession?.handle)
        let surface: [Value] = [200, 140, .double(page.clock), 1, 1, 0, .null, 0]
        func needsScroll(_ id: String) -> Bool { handle.observe([.string("scrollEnqueue"), .string(id), .int(6), .string(""), .double(0), .bool(false), .double(.nan), .bool(false)]) != nil }
        func rows() -> [Int] { (0..<20).filter { needsScroll("row-\($0)") } }
        XCTAssertTrue(page.render(surface, []))
        XCTAssertEqual(handle.pageRect("scroll", false, true), CGRect(x: 0, y: 40, width: 200, height: 100))
        XCTAssertEqual(rows(), Array(3..<20))
        XCTAssertTrue(handle.observe([.string("scrollEnqueue"), .string("scroll"), .int(2), .string(""), .double(20), .bool(false), .double(.nan), .bool(true)]) != nil)
        XCTAssertTrue(page.render(surface, []))
        XCTAssertEqual(rows(), [0] + Array(4..<20))
        page.set("gone", .int(9))
        XCTAssertTrue(page.render(surface, []))
        XCTAssertEqual(rows(), [0] + Array(4..<20).filter { $0 != 9 })
        XCTAssertFalse(needsScroll("scroll"))
    }

    func testPendingRevealTakeCompletionIsSingleShot() {
        var called = 0
        let pending = LoomPendingReveal(id: "row-1", mode: .minimal(edge: .top, previous: "row-0")) {
            called += 1
        }
        let first = pending.takePlacementCompletion()
        XCTAssertNotNil(first)
        XCTAssertNil(pending.takePlacementCompletion())
        first?()
        XCTAssertEqual(called, 1)
    }
}
