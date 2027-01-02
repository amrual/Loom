import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ScrollObserverFlushTests: XCTestCase {
    private func make() throws -> LoomMacPageView {
        let view = try openPage(#"""
        state ids = range(0, 200)
        state pinned = false
        ZStack(alignment: .topLeading) {
            ScrollView {
                List(spacing: 0) {
                    for i in ids key i {
                        Rect().frame(height: 40).fillWidth().id("row_\(i)")
                    }
                }.fillWidth()
            }.fillWidth().fillHeight().id("feed")
            if pinned {
                Rect().frame(width: 36, height: 36).id("pinned")
            }
        }.fillWidth().fillHeight()
        """#, width: 300, height: 400, trust: .app, encoded: true)
        view.structuralAnimation = 0
        view.updateNow()
        return view
    }

    func testAStateChangeFlushedInsideAScrollObserverIsRenderedBeforeTheScrollReturns() throws {
        let view = try make()
        let scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertNil(view.element(id: "pinned"))
        var fired = 0
        view.followPageScroll { element in
            fired += 1
            view.runtime.set("pinned", .bool(element.scrollOffset.y > 100))
            view.updateNow()
        }
        view.scroll(scroll, toOffset: 50, animated: false)
        XCTAssertNil(view.element(id: "pinned"))
        view.scroll(scroll, toOffset: 400, animated: false)
        XCTAssertGreaterThan(fired, 0)
        XCTAssertNotNil(view.attachmentLayer(id: "pinned"))
        view.scroll(scroll, toOffset: 60, animated: false)
        XCTAssertNil(view.element(id: "pinned"))
    }
}
