@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import XCTest

final class DragTests: ScreenTestCase {
    func testADragThatLostItsReleaseEndsAtTheNextPress() throws {
        let screen = try open("""
        Rect().frame(width: 200, height: 200).onDrag { emit("drag", dx, ended, began) }
        """)
        Desktop.screen = screen
        addTeardownBlock { Desktop.screen = nil }
        let page = try XCTUnwrap(screen.leadPage())
        loom_host_open_window(0, "Loom", Float(size.width), Float(size.height), false, false, page)
        let steps: [(UInt32, Float)] = [(1, 100), (3, 120), (0, 100), (1, 100), (3, 120), (2, 120)]
        var next = 0
        _ = try captureData(size, step: { _ in
            guard next < steps.count else { return false }
            loom_host_send_mouse(steps[next].0, steps[next].1, 100, false, 1)
            next += 1
            return true
        })
        XCTAssertEqual(events, ["drag 20 false true", "drag 20 true false", "drag 20 false true", "drag 20 true false"])
    }
}
