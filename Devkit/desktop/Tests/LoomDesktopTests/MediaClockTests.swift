@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import XCTest

final class MediaClockTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 320, height: 160) }
    private var uptime = 5000.0
    private let box = "Rect().fill(\"#ff0000\").frame(width: 20, height: 20).keyframes(x: [0, 200], duration: 1, curve: \"linear\", since: startedAt).id(\"box\")"

    private func open(_ body: String) throws -> Screen {
        let screen = try make("""
        import time
        state startedAt = 0.0
        state closed = false
        ZStack(alignment: .topLeading) { \(body) }.fillWidth().fillHeight()
        on play() { startedAt = time.media() }
        on wait() { after(5) { closed = true } }
        """)
        screen.clock.uptime = { [unowned self] in uptime }
        return screen
    }

    private func x(_ screen: Screen, at time: Double) throws -> Double {
        uptime = 5000 + time
        draw(screen, at: time)
        var reply = screen.hostedPage?.observe([.string("movingOffset"), .string("box")])
        return try XCTUnwrap(reply?.double())
    }

    func testKeyframesPlayFromTheCallAfterAnIdlePeriod() throws {
        let screen = try open(box)
        _ = try x(screen, at: 0)
        XCTAssertEqual(try x(screen, at: 2), 0, accuracy: 0.01)
        uptime = 5007
        XCTAssertTrue(screen.runtime.handle("play", []))
        XCTAssertEqual(screen.runtime.value(of: "startedAt")?.asDouble ?? 0, 5007, accuracy: 1e-6)
        XCTAssertEqual(try x(screen, at: 7.25), 50, accuracy: 0.01)
        XCTAssertEqual(try x(screen, at: 7.75), 150, accuracy: 0.01)
        XCTAssertEqual(try x(screen, at: 9), 0, accuracy: 0.01)
    }

    func testTheClockIsNeverZero() throws {
        for start in [0.0, 5000] {
            let screen = try open("Text(\"\").onAppear { startedAt = time.media() }")
            screen.clock.uptime = { start }
            draw(screen, at: 0)
            XCTAssertGreaterThan(screen.runtime.value(of: "startedAt")?.asDouble ?? 0, 0)
        }
    }

    func testAScriptedMockKeepsItsValue() throws {
        let folder = try temporaryFolder(), file = folder.appendingPathComponent("clock.loom"), mock = folder.appendingPathComponent("clock.mock.json")
        try Data("import time\nstate at = 0.0\nText(\"\\(at)\").onAppear { at = time.media() }".utf8).write(to: file)
        for (script, expected) in [("{\"libraries\": {\"time.media\": 42}}", 42.0), ("{}", nil)] as [(String, Double?)] {
            try Data(script.utf8).write(to: mock)
            let screen = try Screen(Options([file.path, "--mock", mock.path]))
            screen.clock.uptime = { 5000 }
            draw(screen, at: 3)
            XCTAssertEqual(screen.runtime.value(of: "at")?.asDouble ?? 0, expected ?? 5000, accuracy: 1e-6)
        }
    }

    func testTheClockFollowsFramesThatRunAhead() throws {
        let screen = try open("Text(\"\")")
        for time in [0.0, 3] { draw(screen, at: time) }
        XCTAssertTrue(screen.runtime.handle("play", []))
        XCTAssertEqual(screen.runtime.value(of: "startedAt")?.asDouble ?? 0, 5003, accuracy: 1e-6)
    }

    func testAScreenInsideAnotherSharesItsClock() throws {
        let window = try open("Media(\"screen:child\").frame(width: 100, height: 80)"), child = try open(box)
        window.embedded = { _ in child }
        child.clock.uptime = { [unowned self] in uptime }
        draw(window, at: 0)
        uptime = 5000.5
        for time in [10, 11] as [Double] { draw(window, at: time) }
        XCTAssertEqual(child.clock.media, window.clock.media)
        let late = try open("Text(\"\")")
        window.embedded = { _ in late }
        draw(window, at: 12)
        XCTAssertEqual(late.clock.media, window.clock.media)
        XCTAssertEqual(late.clock.media, 5012)
    }

    private func notice() throws -> Screen {
        let screen = try open("Text(\"\")")
        XCTAssertTrue(screen.runtime.handle("wait", []))
        return screen
    }

    func testATimerOfAScreenThatOpensLaterRunsForItsWholeDelay() throws {
        let window = try open("Media(\"screen:child\").frame(width: 100, height: 80)")
        for measuredFirst in [false, true] {
            let child = try notice()
            window.embedded = { _ in child }
            if measuredFirst { _ = child.measure(width: 100, limit: 80, inset: 0, scale: 1, time: window.clock.advanced + 60) }
            let start = window.clock.advanced + 60
            for (delay, closed) in [(0.0, false), (4.9, false), (5.1, true)] {
                uptime = 5000 + start + delay
                draw(window, at: start + delay)
                XCTAssertEqual(child.runtime.value(of: "closed"), .bool(closed), "\(measuredFirst) \(delay)")
            }
        }
    }
}
