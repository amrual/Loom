@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class FrameSourceTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 200, height: 100) }
    override var holdsClock: Bool { true }
    private let parent = "state shown = true\nVStack { if shown { Media(\"screen:child\").frame(width: 200, height: 100) } }"

    func testEmbeddedFrameSourcesPauseWhenTheirAncestorIsHidden() throws {
        for maxFps in [0, 10] {
            let window = try make(parent)
            let source = "import time\nstate ms = 0 from time.frame(\(maxFps))"
            let child = try make("\(source)\nMedia(\"screen:grandchild\").frame(width: 200, height: 100)")
            let grandchild = try make("\(source)\nText(\"\\(ms)\")")
            window.embedded = { $0 == "screen:child" ? child : nil }
            child.embedded = { $0 == "screen:grandchild" ? grandchild : nil }

            func frame(_ time: Double, expecting ms: Double) {
                draw(window, at: time)
                XCTAssertEqual(child.runtime.value(of: "ms")?.asDouble, ms, "child at \(time), maxFps \(maxFps)")
                XCTAssertEqual(grandchild.runtime.value(of: "ms")?.asDouble, ms, "grandchild at \(time), maxFps \(maxFps)")
            }

            frame(0, expecting: 0)
            frame(0.1, expecting: 100)
            var timerFired = false
            let cancelTimer = child.clock.timer(.after, 4.93) { timerFired = true }
            defer { cancelTimer() }
            window.show(["shown": .bool(false)])
            frame(0.2, expecting: 100)
            window.show(["shown": .bool(true)])
            frame(5, expecting: 100)
            XCTAssertFalse(timerFired)
            frame(5.05, expecting: maxFps == 0 ? 150 : 100)
            XCTAssertTrue(timerFired)
            frame(5.1, expecting: 200)
            frame(60, expecting: 450)
        }
    }

    func testSlowSubscribersDoNotCostEachOtherFrames() throws {
        let screen = try make("Text(\"\")")
        var uptime = 0.0, first: [Double] = [], second: [Double] = []
        screen.clock.uptime = { uptime }
        func subscribe(_ receive: @escaping (Double) -> Void) -> () -> Void {
            screen.loomFrames(maxFps: 60) { receive($0); uptime += 0.003 }
        }
        let stopFirst = subscribe { first.append($0) }
        let stopSecond = subscribe { second.append($0) }
        for frame in 1...60 {
            uptime = Double(frame) / 60
            draw(screen, at: uptime)
        }
        XCTAssertEqual(first.count, 60)
        XCTAssertEqual(second.count, 60)
        XCTAssertEqual(second.max() ?? 0, 1.0 / 60, accuracy: 1e-9)
        stopFirst()
        stopSecond()
        XCTAssertNil(screen.clock.next)
    }

    func testARunningFrameSourceDoesNotKeepAClosedScreen() throws {
        func playAndClose() throws -> () -> Screen? {
            let screen = try make("import time\nstate ms = 0 from time.frame()\nText(\"\\(ms)\")")
            for time in [0, 0.1] { draw(screen, at: time) }
            XCTAssertEqual(screen.runtime.value(of: "ms")?.asDouble, 100)
            return { [weak screen] in screen }
        }
        let closed = try playAndClose()
        XCTAssertNil(closed())
    }
}
