import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class PressHostTests: LoomUITestCase {
    func testWindowMovingBackToItsOriginalPositionCancelsTheTap() throws {
        let view = shown(try openPage("""
        state taps = 0
        ZStack(alignment: .topLeading) { Rect().frame(width: 80, height: 60).margin(leading: 100, top: 50).onTap { taps += 1 } }
        """, width: 400, height: 300, encoded: true))
        XCTAssertEqual(view.dragThreshold, 3)
        let window = try XCTUnwrap(view.window)
        let origin = window.frame.origin
        let start = CGPoint(x: 130, y: 70)
        view.mouseDown(with: event(view, .leftMouseDown, start))
        window.setFrameOrigin(CGPoint(x: origin.x + 50, y: origin.y))
        NotificationCenter.default.post(name: NSWindow.didMoveNotification, object: window)
        window.setFrameOrigin(origin)
        view.mouseUp(with: event(view, .leftMouseUp, start))
        XCTAssertEqual(integer(view, "taps"), 0)
    }

    func testATapBindsItsModifiersAndItsPointInTheDocument() throws {
        let view = shown(try openPage("""
        state taps = 0
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 30, height: 240).margin(leading: 14, top: 20).onTap { taps += contains(modifiers, "shift") && x == 15 && rootY == 120 ? 10 : 1 }
        }
        """, width: 400, height: 300, encoded: true))
        for (flags, taps) in [(NSEvent.ModifierFlags.shift, 10), ([], 11)] {
            view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 29, y: 120), flags: flags))
            view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 29, y: 120), flags: flags))
            XCTAssertEqual(integer(view, "taps"), taps)
        }
    }
}
