import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class GlideCoverTests: XCTestCase {
    func testAHostedDrawingIsVisibleAheadOfAGlideAndGoesBackWhenItEnds() throws {
        hold(LoomFrameClock.assumeVisible, true) { LoomFrameClock.assumeVisible = $0 }
        let hosted = openPage(document: Document(nodes: [Node(kind: .spacer)]), trust: .app, usesContextInk: true)
        let view = openPage(document: try LoomCompiler.compile("""
        ScrollView { Media("tall").fillWidth().frame(height: 3000) }.fillWidth().fillHeight().id("scroll")
        """), frame: NSRect(x: 0, y: 0, width: 200, height: 300), media: { _, _ in LoomHostedControl(hosted) })
        let window = makeWindow(view, deferred: true)
        defer { window.close() }
        view.updateNow()
        window.displayIfNeeded()
        var reported: [CGRect] = []
        hosted.onVisibleRectChange = { reported.append($0) }
        XCTAssertEqual(reported, [CGRect(x: 0, y: 0, width: 200, height: 300)])

        let scroll = try XCTUnwrap(view.scrollElement(id: "scroll"))
        var clock = Date().timeIntervalSince1970
        for phase in [128, 1] + Array(repeating: 2, count: 9) + [4] as [Int64] {
            if phase == 4 { view.scroll(scroll, toOffset: 0) }
            view.scrollWheel(with: try event(phase == 1 || phase == 2 ? -6000.0 / 120 : 0, phase: phase, at: clock), at: CGPoint(x: 100, y: 100))
            _ = view.display.advance(to: clock)
            clock += 1.0 / 120
        }
        XCTAssertTrue(view.shownScroll(in: "scroll")?.glides == true)
        XCTAssertGreaterThan(hosted.visibleRect.maxY, 400)
        var glided = 0
        while view.shownScroll(in: "scroll")?.glides == true, glided < 2000 {
            XCTAssertLessThanOrEqual(hosted.visibleRect.minY, max(0, scroll.scrollOffset.y))
            XCTAssertGreaterThanOrEqual(hosted.visibleRect.maxY, min(3000, scroll.scrollOffset.y + 300))
            clock += 1.0 / 120
            _ = view.display.advance(to: clock)
            view.updateNow()
            glided += 1
        }
        XCTAssertGreaterThan(scroll.scrollOffset.y, 500)
        XCTAssertEqual(hosted.visibleRect, CGRect(x: 0, y: scroll.scrollOffset.y, width: 200, height: 300))
        XCTAssertEqual(reported.last, hosted.visibleRect)
        XCTAssertLessThan(reported.count, glided / 4)
    }
}
