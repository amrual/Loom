@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class PressHandlersTests: XCTestCase {
    private let size = CGSize(width: 240, height: 120)

    private func calls(_ body: String, _ gesture: (Screen, (Double) -> Void) -> Void) throws -> [String] {
        let screen = try Screen(document: try LoomCompiler.compile(body), title: "", size: size, state: [:])
        var heard: [String] = []
        screen.hear { name, _ in heard.append(name) }
        screen.opened = { heard.append("open \($0)") }
        screen.clock.uptime = { 0 }
        var time = 0.0
        func wait(_ pause: Double) {
            time += pause
            screen.frame(size, scale: 1, time: time)
        }
        wait(0.1)
        gesture(screen, wait)
        wait(1)
        return heard
    }

    func testAClickOnARippleRunsItsTapOnce() throws {
        XCTAssertEqual(try calls("Rect().fill(\"#FF0000\").ripple(\"#000000\").onTap { emit(\"tap\") }.fillWidth().fillHeight()") { screen, _ in
            screen.click(CGPoint(x: 60, y: 60))
        }, ["tap"])
    }

    func testAClickOnALinkOpensItOnce() throws {
        XCTAssertEqual(try calls("Text(\"[one](https://example.com)\", markdown: true).onTap { emit(\"tap\") }.fillWidth().fillHeight()") { screen, _ in
            screen.click(CGPoint(x: 8, y: 60))
        }, ["open https://example.com"])
    }

    func testADragRunsItsHandlerForEveryMoveAndTheRelease() throws {
        XCTAssertEqual(try calls("Rect().fill(\"#FF0000\").onTap { emit(\"tap\") }.onDrag { emit(\"drag\") }.fillWidth().fillHeight()") { screen, wait in
            screen.down(CGPoint(x: 20, y: 60), button: 0, clicks: 1, modifiers: 0)
            for x in [60.0, 100] {
                screen.move(CGPoint(x: x, y: 60), held: true)
                wait(0.1)
            }
            screen.up(CGPoint(x: 100, y: 60), button: 0, clicks: 1, modifiers: 0)
        }, ["drag", "drag", "drag"])
    }

    func testAHeldPressRunsTheLongPressAndNoTap() throws {
        XCTAssertEqual(try calls("Button(\"Send\") { emit(\"tap\") }.onLongPress { emit(\"hold\") }.fillWidth().fillHeight()") { screen, wait in
            screen.down(CGPoint(x: 60, y: 60), button: 0, clicks: 1, modifiers: 0)
            wait(1)
            screen.up(CGPoint(x: 60, y: 60), button: 0, clicks: 1, modifiers: 0)
        }, ["hold"])
    }

    func testACancelledPressRunsNoLongPressAfterTheRelease() throws {
        XCTAssertEqual(try calls("Button(\"Send\") { emit(\"tap\") }.onLongPress { emit(\"hold\") }.fillWidth().fillHeight()") { screen, wait in
            screen.down(CGPoint(x: 60, y: 60), button: 0, clicks: 1, modifiers: 0)
            screen.settlePress()
            wait(1)
            screen.up(CGPoint(x: 60, y: 60), button: 0, clicks: 1, modifiers: 0)
        }, [])
    }

    func testADoubleClickRunsTheDoubleTapOnce() throws {
        XCTAssertEqual(try calls("Rect().fill(\"#FF0000\").onTap { emit(\"tap\") }.onDoubleTap { emit(\"double\") }.fillWidth().fillHeight()") { screen, _ in
            screen.click(CGPoint(x: 60, y: 60))
            screen.click(CGPoint(x: 60, y: 60), clicks: 2)
        }, ["tap", "double", "tap"])
    }

    func testAClickOnAToggleReportsOneChange() throws {
        XCTAssertEqual(try calls("Toggle(false).onChange { emit(\"change\") }") { screen, _ in
            screen.click(CGPoint(x: 120, y: 60))
        }, ["change"])
    }

    func testAClickOnASceneRunsItsTapOnce() throws {
        XCTAssertEqual(try calls("""
        on tap3d(id, x, y, z) { emit("tap3d") }
        Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])) { Mesh(.box) }.fillWidth().fillHeight()
        """) { screen, _ in
            screen.click(CGPoint(x: 120, y: 60))
        }, ["tap3d"])
    }
}
