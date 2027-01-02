import XCTest
import LoomCore
@testable import LoomUI

final class PagingTests: XCTestCase {
    func testSectionPagesForwardVelocityAndClampTravel() {
        var pages = LoomSectionPages(count: 3, selected: 1)
        _ = pages.track(10, width: 200)
        XCTAssertEqual(pages.target(width: 200, velocity: 300), 0)
        _ = pages.track(-260, width: 200)
        XCTAssertEqual(pages.offset, -200)
    }

    func testACopiedGestureCanDeclineTheFirstMoveIndependently() {
        var gesture = LoomPaging()
        func move(_ state: inout LoomPaging, _ x: CGFloat, _ accepts: Bool) -> LoomPaging.Step {
            state.handle(InputEventStub(dx: x, phase: x == 0 ? .began : .changed, at: 1), inverted: true) { _ in accepts }.step
        }
        XCTAssertEqual(move(&gesture, 0, false), .none)
        var other = gesture
        XCTAssertEqual(move(&gesture, 12, true), .begin(12))
        XCTAssertEqual(move(&other, 12, false), .none)
        XCTAssertEqual(move(&gesture, 3, false), .track(3))
        XCTAssertFalse(other.isPaging)
    }
}
