import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ChatHistoryArrivalSlideTests: LoomUITestCase {
    private func row(_ k: Int, _ h: Double = 50) -> Value {
        .record(["k": .int(k), "h": .double(h)])
    }

    private func make() throws -> LoomMacPageView {
        let view = try openPage("""
        state rows = []
        ScrollView(anchor: .bottom) {
            List(spacing: 0) {
                for row in rows key row.k { Rect().fill("#3366cc").frame(height: row.h).fillWidth().id("m\\(row.k)") }
            }
        }.fillWidth().fillHeight().id("history")
        """, width: 300, height: 400, encoded: true)
        view.structuralAnimation = 0.2
        view.runtime.rowHeightHint = { _, item in
            guard case let .record(r) = item, let h = r["h"]?.asDouble else { return nil }
            return CGFloat(h)
        }
        let window = keepWindow(view, frame: NSRect(x: 200, y: 200, width: 300, height: 400))
        view.runtime.set("rows", .list((1...40).map { row($0) }))
        view.updateNow()
        window.orderFrontRegardless()
        CATransaction.flush()
        return view
    }

    func testAHeldArrivalThenAnAnimatedScrollToTheNewBottomStartsWhereTheHistoryWas() throws {
        let view = try make()
        let scroll = try XCTUnwrap(view.pageScroll)
        let display = ListTestRenderer.offscreen(view.layer)
        defer { withExtendedLifetime(display) {} }
        let before = scroll.scrollOffset.y
        XCTAssertEqual(before, scroll.maxScrollOffset, accuracy: 0.5)
        let held = try XCTUnwrap(view.scrollPosition())
        CATransaction.begin()
        view.setScrollPosition(held, updateImmediately: false)
        let structural = view.structuralAnimation
        view.structuralAnimation = 0
        XCTAssertTrue(view.runtime.applyListOps("rows", [.insert(at: 40, record: row(41, 70))]))
        view.updateNow()
        view.structuralAnimation = structural
        view.setScrollPosition(nil)
        let arrival = try XCTUnwrap(view.pageScroll)
        let target = arrival.maxScrollOffset
        view.jumpRows(in: "history", to: target, duration: 0.2, timing: .named("easeOut"))
        CATransaction.commit()
        XCTAssertEqual(arrival.scrollOffset.y, before, accuracy: 0.5, "the arrival is held below the viewport")
        let slide = try XCTUnwrap(LoomPageScroll(view.session.handle))
        XCTAssertEqual(try XCTUnwrap(slide.goal), target, accuracy: 0.5)
        XCTAssertEqual(target - slide.scrollOffset.y, 70, accuracy: 0.5, "the content slides from where it was shown")
        for _ in 0..<3 {
            RunLoop.current.run(until: Date().addingTimeInterval(0.02))
            view.updateNow()
            CATransaction.flush()
        }
        let later = try XCTUnwrap(LoomPageScroll(view.session.handle))
        XCTAssertEqual(try XCTUnwrap(later.goal), target, accuracy: 0.5)
        XCTAssertGreaterThan(later.scrollOffset.y, slide.scrollOffset.y)
        XCTAssertGreaterThan(target - later.scrollOffset.y, 1, "a later frame keeps the slide")
    }
}
