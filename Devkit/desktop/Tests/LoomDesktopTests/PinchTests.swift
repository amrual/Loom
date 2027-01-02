@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class PinchTests: ScreenTestCase {
    func testReplacingTheScreenCancelsAPinchAtItsLastPoint() throws {
        let screen = try make("Rect().fillWidth().fillHeight().onMagnify { emit(\"pinch\", magnification, ended, x, y, cancelled) }"), next = try make("Rect()")
        hold(Desktop.screen, screen) { Desktop.screen = $0 }
        screen.frame(size, scale: 1, time: 0)
        screen.pinch(CGPoint(x: 10, y: 20), by: 0, .began)
        Desktop.screen = screen
        screen.pinch(CGPoint(x: 30, y: 40), by: 0.5, .changed)
        Desktop.screen = next
        screen.pinch(CGPoint(x: 50, y: 60), by: 0, .ended)
        XCTAssertEqual(events, ["pinch 0 false 10 20 false", "pinch 0.5 false 30 40 false", "pinch 0 true 30 40 true"])
    }

    func testReplacingAPinchedChildCancelsOnlyTheDepartingScreen() throws {
        let window = try make("VStack(spacing: 0) { Rect().frame(width: 200, height: 50); Media(\"screen:child\").frame(width: 200, height: 150) }")
        var child = try make("Rect().fillWidth().fillHeight().onMagnify { emit(\"old\", magnification, ended, x, y, cancelled) }")
        let next = try make("Rect().fillWidth().fillHeight().onMagnify { emit(\"new\", ended, cancelled) }")
        window.embedded = { _ in child }
        window.frame(size, scale: 1, time: 0)
        window.pinch(CGPoint(x: 30, y: 60), by: 0, .began)
        window.frame(size, scale: 1, time: 1)
        window.pinch(CGPoint(x: 40, y: 80), by: 0.5, .changed)
        child = next
        window.frame(size, scale: 1, time: 2)
        window.pinch(CGPoint(x: 50, y: 90), by: 0, .ended)
        window.pinch(CGPoint(x: 50, y: 90), by: 0, .began)
        window.pinch(CGPoint(x: 50, y: 90), by: 0, .ended)
        XCTAssertEqual(events, ["old 0 false 30 10 false", "old 0.5 false 40 30 false", "old 0 true 40 30 true", "new false false", "new true false"])
    }

    func testFinishingAPinchCanDismissItsOwnScreen() throws {
        let screen = try make("Rect().fillWidth().fillHeight().onMagnify { emit(\"pinch\", ended, cancelled) }")
        hold(Desktop.screen, screen) { Desktop.screen = $0 }
        screen.emitted = { _, args in
            self.events.append(args.map(\.text).joined(separator: " "))
            if args.first == .bool(true) { Desktop.screen = nil }
            return true
        }
        screen.frame(size, scale: 1, time: 0)
        screen.pinch(CGPoint(x: 10, y: 20), by: 0, .began)
        screen.pinch(CGPoint(x: 30, y: 40), by: 0, .ended)
        XCTAssertEqual(events, ["false false", "true false"])
    }

    func testAnEmbeddedScreenTakesThePinch() throws {
        let window = try make("VStack(spacing: 0) { Rect().frame(width: 200, height: 50); Media(\"screen:child\").frame(width: 200, height: 150) }")
        let child = try make("Rect().fillWidth().fillHeight().onMagnify { emit(\"child\", magnification, x, y) }")
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        window.pinch(CGPoint(x: 30, y: 60), by: 0, .began)
        window.pinch(CGPoint(x: 30, y: 60), by: 0.25, .changed)
        XCTAssertEqual(events, ["child 0 30 10", "child 0.25 30 10"])
    }

    func testAnEmbeddedScreenTakesTheTurnAndItsReplacementCancelsIt() throws {
        let window = try make("VStack(spacing: 0) { Rect().frame(width: 200, height: 50); Media(\"screen:child\").frame(width: 200, height: 150) }")
        let next = try make("Rect()")
        var child = try make("Rect().fillWidth().fillHeight().onRotate { emit(\"old\", degrees, x, y, cancelled) }")
        window.embedded = { _ in child }
        window.frame(size, scale: 1, time: 0)
        window.twist(CGPoint(x: 30, y: 60), by: 0, .began)
        window.frame(size, scale: 1, time: 1)
        window.twist(CGPoint(x: 40, y: 80), by: 6, .changed)
        child = next
        window.frame(size, scale: 1, time: 2)
        window.twist(CGPoint(x: 50, y: 90), by: 6, .changed)
        XCTAssertEqual(events, ["old 0 30 10 false", "old 6 40 30 false", "old 0 40 30 true"])
    }
}
