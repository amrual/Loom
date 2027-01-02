import Foundation
import LoomCompiler
import LoomCore
import XCTest

final class InputGestureSliderRulesTests: XCTestCase {
    private func compile(_ source: String, rightToLeft: Bool = false) throws -> LoomLayoutSession {
        let session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroMeasurer(), trust: .app, visibleRowsOnly: true)
        _ = session.runtime.flush()
        session.engine.rightToLeft = rightToLeft
        session.engine.placePage(session.runtime, in: CGSize(width: 200, height: 100))
        return session
    }

    func testGestureTargetFollowDropsDetachedElements() throws {
        let runtime = try compile("state shown = true\nVStack { if shown { Rect().frame(width: 40, height: 20).id(\"box\") } }").runtime
        var box: Element?
        runtime.root.forEachDescendant { if $0.style.id == "box" { box = $0 } }
        let child = try XCTUnwrap(box)
        var target = LoomGestureTarget(child, in: runtime)
        XCTAssertTrue(target.follow(in: runtime) === child)
        runtime.set("shown", .bool(false))
        _ = runtime.flush()
        XCTAssertNil(target.follow(in: runtime))
    }

    func testCaptureHintRulesEnforceMinimumWidthAndVisibilitySchedule() {
        XCTAssertFalse(LoomCaptureHintPlan.canShow(text: nil, width: 200))
        XCTAssertFalse(LoomCaptureHintPlan.canShow(text: "", width: 200))
        XCTAssertFalse(LoomCaptureHintPlan.canShow(text: "Press Esc", width: 40))
        XCTAssertTrue(LoomCaptureHintPlan.canShow(text: "Press Esc", width: 41))
    }

    func testLeftAndRightWaitForABusyControl() {
        XCTAssertTrue(LoomFocusedControlKey.consumesWhenBusy("left"))
        XCTAssertTrue(LoomFocusedControlKey.consumesWhenBusy("right"))
        XCTAssertFalse(LoomFocusedControlKey.consumesWhenBusy("up"))
    }
}
