import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class LongPressDelayTests: LoomUITestCase {
    var scheduled: [(delay: TimeInterval, item: DispatchWorkItem)] = []
    var savedSchedule: ((TimeInterval, DispatchWorkItem) -> Void)?

    override func setUp() {
        savedSchedule = LoomMacPageView.scheduleLongPressWork
        LoomMacPageView.scheduleLongPressWork = { [unowned self] delay, item in self.scheduled.append((delay, item)) }
    }

    override func tearDown() {
        if let savedSchedule { LoomMacPageView.scheduleLongPressWork = savedSchedule }
        scheduled = []
        super.tearDown()
    }

    private func makeView(_ modifier: String = ".onLongPress(delay: 0.25) { holds += 1 }") throws -> LoomMacPageView {
        return shown(try openPage("""
        state holds = 0
        state taps = 0
        state drags = []
        state ends = 0
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 100, height: 100)
                .onTap { taps += 1 }
                \(modifier)
                .onDrag { if ended { ends += 1 } else { drags = drags + [dx] } }
                .id("tile")
        }
        """, width: 300, height: 200, encoded: true))
    }

    func testHoldUsesThePerViewDelayThenDragsOnEveryMoveAndNeverTaps() throws {
        let view = try makeView()
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 50, y: 50)))
        XCTAssertEqual(scheduled.map(\.delay), [0.25])
        scheduled.first?.item.perform()
        XCTAssertEqual(int(view, "holds"), 1)
        view.mouseDragged(with: event(view, .leftMouseDragged, CGPoint(x: 51, y: 50)))
        XCTAssertEqual(view.runtime.value(of: "drags"), .list([.double(1)]))
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 51, y: 50)))
        XCTAssertEqual(int(view, "ends"), 1)
        XCTAssertEqual(int(view, "taps"), 0)
        XCTAssertEqual(int(view, "holds"), 1)
    }

    func testReleaseRightAfterTheHoldEndsTheDragWithoutTapping() throws {
        let view = try makeView()
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 50, y: 50)))
        scheduled.first?.item.perform()
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 50, y: 50)))
        XCTAssertEqual(int(view, "ends"), 1)
        XCTAssertEqual(int(view, "taps"), 0)
    }

    func testAShortClickStillTaps() throws {
        let view = try makeView()
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 50, y: 50)))
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 50, y: 50)))
        scheduled.first?.item.perform()
        XCTAssertEqual(int(view, "taps"), 1)
        XCTAssertEqual(int(view, "holds"), 0)
        XCTAssertEqual(int(view, "ends"), 0)
    }

    func testWithoutADelayTheViewWideDelayAppliesAndTheDragKeepsItsThreshold() throws {
        let view = try makeView(".onLongPress { holds += 1 }")
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 50, y: 50)))
        XCTAssertEqual(scheduled.map(\.delay), [LoomPointerPress.holdDelay])
        scheduled.first?.item.perform()
        view.mouseDragged(with: event(view, .leftMouseDragged, CGPoint(x: 51, y: 50)))
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 51, y: 50)))
        XCTAssertEqual(int(view, "holds"), 1)
        XCTAssertEqual(view.runtime.value(of: "drags"), .list([]))
        XCTAssertEqual(int(view, "ends"), 0)
        XCTAssertEqual(int(view, "taps"), 0)
    }

    func testTheLongPressDelayModifierMatchesTheArgument() throws {
        let view = try makeView(".onLongPress { holds += 1 }.longPressDelay(0.5)")
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 50, y: 50)))
        XCTAssertEqual(scheduled.map(\.delay), [0.5])
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 50, y: 50)))
    }
}
