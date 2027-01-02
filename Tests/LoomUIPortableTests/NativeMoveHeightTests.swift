#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class NativeMoveHeightTests: HeldMotionTestCase {
    private final class Control: LoomHostProvider {
        let nativeHost: LoomHost

        init(frame: CGRect) { nativeHost = LoomHostView(frame: frame) }

        func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
    }

    private let start = CGRect(x: 20, y: 10, width: 300, height: 200)
    private let linear = LoomCurve(kind: .timing("linear"), duration: 1, delay: 0)

    private func checkHeightMotion(_ view: LoomHostView, move: (CGRect, LoomCurve?) -> Void) {
        let placed = CGRect(x: 20, y: 10, width: 300, height: 120)
        move(placed, linear)
        XCTAssertEqual(view.frame, placed)
        XCTAssertEqual(view.bounds, CGRect(origin: .zero, size: placed.size))
        XCTAssertEqual(view.shownFrame.height, 200, accuracy: 0.01)
        pass(0.5)
        XCTAssertGreaterThan(view.shownFrame.height, 120)
        XCTAssertLessThan(view.shownFrame.height, 200)
        XCTAssertEqual(view.shownFrame.height, 160, accuracy: 0.01)
        pass(0.5)
        XCTAssertEqual(view.shownFrame, placed)

        let taller = CGRect(x: 20, y: 10, width: 300, height: 200)
        move(taller, linear)
        pass(0.5)
        XCTAssertEqual(view.shownFrame.height, 160, accuracy: 0.01)
        let shorter = CGRect(x: 20, y: 10, width: 300, height: 100)
        move(shorter, linear)
        XCTAssertEqual(view.frame, shorter)
        XCTAssertEqual(view.shownFrame.height, 160, accuracy: 0.01)
        pass(0.5)
        XCTAssertEqual(view.shownFrame.height, 130, accuracy: 0.01)
        pass(0.5)
        XCTAssertEqual(view.shownFrame, shorter)

        let moving = CGRect(x: 20, y: 10, width: 300, height: 180)
        move(moving, linear)
        pass(0.25)
        XCTAssertEqual(view.shownFrame.height, 120, accuracy: 0.01)
        let immediate = CGRect(x: 20, y: 10, width: 300, height: 150)
        move(immediate, nil)
        XCTAssertEqual(view.frame, immediate)
        XCTAssertEqual(view.shownFrame, immediate)
        pass(1)
        XCTAssertEqual(view.shownFrame, immediate)
    }

    func testASlotMoveAnimatesHeightFromShownToPlaced() {
        let host = LoomHostView(frame: start), slot = LoomViewSlot(host)
        checkHeightMotion(host) { slot.move(to: $0, curve: $1) }
    }

    func testAContainerMoveAnimatesHeightFromShownToPlaced() {
        let container = LoomNativeContainer.wrapping(Control(frame: start))
        checkHeightMotion(container.view) { container.move(to: $0, curve: $1) }
    }
}
#endif
