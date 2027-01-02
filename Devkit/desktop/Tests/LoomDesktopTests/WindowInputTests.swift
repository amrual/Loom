@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class WindowInputTests: XCTestCase {
    private let size = CGSize(width: 200, height: 200)
    private var events: [String] = []

    private func open(_ source: String, _ name: String = "") throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile("""
        on windowInput(kind, dx, dy, phase, precise, over, momentum) { emit("input", kind, dx, dy, phase, precise, over, momentum) }
        \(source)
        """), title: "", size: size, state: [:])
        screen.hear { event, arguments in self.events.append(((name.isEmpty ? [] : [name]) + (event == "input" ? [] : [event]) + arguments.map(\.text)).joined(separator: " ")) }
        return screen
    }

    private func press(_ screen: Screen, _ x: Double, _ y: Double, _ button: UInt32) {
        screen.click(CGPoint(x: x, y: y), button: button)
    }

    func testAnEmbeddedScreenHearsTheWholeWindow() throws {
        let window = try open("VStack(spacing: 0) { Rect().frame(width: 200, height: 100); Media(\"screen:child\").frame(width: 200, height: 100) }", "window")
        let child = try open("Rect().fillWidth().fillHeight()", "child")
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        press(window, 50, 50, 0)
        press(window, 50, 150, 0)
        XCTAssertEqual(events, ["window press 0 0  false true false", "child press 0 0  false false false", "window press 0 0  false true false", "child press 0 0  false true false"])
    }
}
