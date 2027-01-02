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

    func testWindowInputDoesNotHitTestBranchesWithoutListeners() throws {
        let window = try open("Media(\"screen:child\").fillWidth().fillHeight()")
        let child = try Screen(document: LoomCompiler.compile("Rect().fillWidth().fillHeight()"), title: "", size: size, state: [:])
        window.embedded = { _ in child }
        window.frame(size, scale: 1, time: 0)
        let point = CGPoint(x: 50, y: 50)
        XCTAssertTrue(window.child(point) === child)
        var probes = 0
        child.isReached = { _ in probes += 1; return true }
        window.announce(.primary(control: false), at: point)
        XCTAssertEqual(probes, 0)
        XCTAssertEqual(events, ["press 0 0  false true false"])
    }
}
