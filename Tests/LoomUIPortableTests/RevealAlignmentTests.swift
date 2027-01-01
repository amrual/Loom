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
        let page = try XCTUnwrap(LoomHeadlessPage.start(document: document, trust: .app))
        let handle = try XCTUnwrap(page.pageSession?.handle)
        let size = CGSize(width: 200, height: 140)
        func needsScroll(_ id: String) -> Bool { handle.observe([.string("scrollEnqueue"), .string(id), .int(6), .string(""), .double(0), .bool(false), .double(.nan), .bool(false)]) != nil }
        func rows() -> [Int] { (0..<20).filter { needsScroll("row-\($0)") } }
        XCTAssertTrue(page.step(in: size))
        XCTAssertEqual(page.frame("scroll"), CGRect(x: 0, y: 40, width: 200, height: 100))
        XCTAssertEqual(rows(), Array(3..<20))
        XCTAssertTrue(handle.observe([.string("scrollEnqueue"), .string("scroll"), .int(2), .string(""), .double(20), .bool(false), .double(.nan), .bool(true)]) != nil)
        XCTAssertTrue(page.step(in: size))
        XCTAssertEqual(rows(), [0] + Array(4..<20))
        page.set("gone", .int(9))
        XCTAssertTrue(page.step(in: size))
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
