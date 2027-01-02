@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class PagerWheelTests: WindowStageTestCase {
    private func wheel(_ travel: CGFloat, _ phase: LoomEventPhase, y: CGFloat, time: TimeInterval) -> DesktopInputEvent {
        DesktopInputEvent(.scroll, at: CGPoint(x: 150, y: y), clickCount: 0, dx: LoomView.isScrollInverted ? -travel : travel, phase: phase, precise: true, time: time)
    }

    override var size: CGSize { CGSize(width: 300, height: 100) }

    override func setUpWithError() throws {
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
        prepareDesktopText()
        try super.setUpWithError()
    }

    private func show(_ source: String, id: String = "pager") throws -> (view: LoomView, element: Element) {
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        view.updateNow()
        draw(at: 0)
        return (view, try XCTUnwrap(view.element(id: id)))
    }

    private func draw(at time: Double) {
        LoomHostMotion.now = { time }
        stage.draw(in: size, at: time)
    }

    private func swipe(_ view: LoomView, _ travel: [CGFloat], from time: Double, y: CGFloat = 75) {
        _ = view.pagerWheel(wheel(0, .began, y: y, time: time))
        for (index, dx) in travel.enumerated() { _ = view.pagerWheel(wheel(dx, .changed, y: y, time: time + 0.01 * Double(index + 1))) }
    }

    private func lift(_ view: LoomView, at time: Double) { _ = view.pagerWheel(wheel(0, .ended, y: 75, time: time)) }

    func testASecondSwipeTakesThePageOutOfItsGlide() throws {
        let (view, pager) = try show("""
        state page = 0
        Pager(selection: $page) { Rect(); Rect(); Rect() }.frame(width: 300, height: 100).id("pager")
        """)
        swipe(view, [60, 60], from: 1)
        lift(view, at: 2)
        draw(at: 2)
        draw(at: 2.05)
        let shown = pager.scrollOffset.x
        XCTAssertTrue(shown > 120 && shown < 300, "\(shown)")
        swipe(view, [-30], from: 2.05)
        XCTAssertEqual(pager.scrollOffset.x, shown - 30, accuracy: 0.001)
        draw(at: 2.1)
        XCTAssertEqual(pager.scrollOffset.x, shown - 30, accuracy: 0.001, "the page stays under the finger")
        _ = view.pagerWheel(wheel(-30, .changed, y: 75, time: 2.12))
        draw(at: 3)
        XCTAssertEqual(pager.scrollOffset.x, shown - 60, accuracy: 0.001)
        lift(view, at: 4)
        draw(at: 4)
        draw(at: 5)
        XCTAssertEqual(pager.scrollOffset.x, pager.pagerRest)
        XCTAssertEqual(pager.pagerOffset, 0)
    }

    func testHostRefusalDoesNotBeginEitherNestedTurn() throws {
        let (view, _) = try show("""
        state inner = 0
        state outer = 1
        Pager(selection: $outer) {
            Rect()
            Pager(selection: $inner) { Rect(); Rect() }.fillWidth().fillHeight().onPage { emit("inner") }.id("inner")
            Rect()
        }.fillWidth().fillHeight().onPage { emit("outer") }.id("pager")
        """)
        var heard: [String] = [], pages: [[Value?]] = []
        view.onEmit = { name, _ in heard.append(name) }
        view.shouldScroll = { _ in false }
        let swipe = { loom_host_send_swipe(150, 50, -230) }
        let read = { pages.append(["inner", "outer"].map { view.runtime.value(of: $0) }) }
        ledSteps([swipe, {}, read, { view.shouldScroll = nil; XCTAssertEqual(heard, []) }, swipe, {}, read])
        XCTAssertEqual(pages, [[.int(0), .int(1)], [.int(1), .int(2)]])
        XCTAssertEqual(heard, ["inner", "outer"])
    }

    func testOnlyAnOpenRowThatKeepsAnEdgeStopsThePager() throws {
        for (edge, page) in [("", 1), (", edge: 40", 0)] {
            let (view, _) = try show("""
            state page = 0
            Pager(selection: $page) {
                VStack(spacing: 0) {
                    Rect().frame(width: 300, height: 50).id("row").reveal(trailing: [["id": "pin", "title": "Pin"]]\(edge)) {}
                    Rect().frame(width: 300, height: 50)
                }
                Rect()
            }.frame(width: 300, height: 100).id("pager")
            """, id: "row")
            let screen = try XCTUnwrap(view.surface as? Screen)
            screen.painter.swipes.isInverted = { true }
            ledSteps([{ loom_host_send_swipe(280, 25, -80) }, {}])
            XCTAssertEqual(screen.swipedRow?.isOpen, true, edge)
            XCTAssertTrue(view.ownsHorizontalSwipe(atWindowPoint: CGPoint(x: 150, y: 75)) { _ in 0 }, "an open row keeps the swipe of the screen")
            swipe(view, [60, 60], from: 2)
            lift(view, at: 3)
            XCTAssertEqual(view.runtime.value(of: "page"), .int(page), edge)
            view.removeFromSuperview()
        }
    }
}
