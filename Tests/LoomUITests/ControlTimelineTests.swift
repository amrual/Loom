import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class AnimatedProbe: LoomNativeAnimatedControl {
    let view = NSView()
    var applied: [[String: Double]] = []
    var events: [(String, [Value])] = []
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
    func apply(_ values: [String: Double]) { applied.append(values) }
    func handle(event name: String, arguments: [Value]) { events.append((name, arguments)) }
}

@MainActor
final class ControlTimelineTests: LoomUITestCase {
    func testParameterKeyframesReachTheControlOncePerFrameWhileRunningAndFireTheirEventsOnce() throws {
        guard !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else { throw XCTSkip("Reduce motion freezes the timeline") }
        let probe = AnimatedProbe()
        let source = """
        state go = false
        VStack {
            Media("diamond").frame(width: 50, height: 50)
                .keyframes(params: go ? ["width": [34, 60, 18], "speed": [0.24, 6.5, 6.5]] : nil, events: go ? [["at": 0.5, "name": "spin", "args": [7, 0.7]]] : [], times: [0, 0.5, 1], duration: 1).id("d")
        }
        """
        let view = openPage(document: try LoomCompiler.compile(source), frame: NSRect(x: 0, y: 0, width: 200, height: 200), trust: .app, rendersInitially: false)
        view.media = { _, _ in probe }
        let clock = view.frameClock
        clock.useManualTime(period: 1.0 / 60)
        host(view)
        clock.advanceManual(to: clock.frameTarget + clock.framePeriod)
        XCTAssertTrue(probe.applied.isEmpty)
        view.runtime.set("go", .bool(true))
        view.updateNow()
        XCTAssertEqual(probe.applied.last?["width"] ?? -1, 34, accuracy: 1e-9)
        let first = probe.applied.count
        for _ in 0..<30 { clock.advanceManual(to: clock.frameTarget + clock.framePeriod) }
        XCTAssertEqual(probe.applied.count - first, 30)
        XCTAssertEqual(probe.applied.last?["width"] ?? -1, 60, accuracy: 1e-6)
        XCTAssertEqual(probe.applied.last?["speed"] ?? -1, 6.5, accuracy: 1e-6)
        XCTAssertEqual(probe.events.map(\.0), ["spin"])
        XCTAssertEqual(probe.events.first?.1, [.int(7), .double(0.7)])
        for _ in 0..<45 { clock.advanceManual(to: clock.frameTarget + clock.framePeriod) }
        XCTAssertEqual(probe.applied.last?["width"] ?? -1, 18, accuracy: 1e-6)
        let settled = probe.applied.count
        for _ in 0..<10 { clock.advanceManual(to: clock.frameTarget + clock.framePeriod) }
        XCTAssertEqual(probe.applied.count, settled)
        XCTAssertEqual(probe.events.count, 1)
        XCTAssertFalse(clock.isRunning)
        XCTAssertEqual(probe.applied[first + 14]["width"] ?? -1, 47, accuracy: 1e-6)
    }

    func testReduceMotionFreezesOnTheLastValuesWithoutEventsAndARecreatedControlGetsTheCurrentValues() throws {
        hold(LoomAccessibilityDisplay.reduceMotion, { true }) { LoomAccessibilityDisplay.reduceMotion = $0 }
        var probes: [AnimatedProbe] = []
        let source = """
        state go = false
        VStack {
            Media("diamond").frame(width: 50, height: 50)
                .keyframes(params: go ? ["width": [34, 60, 18]] : nil, events: go ? [["at": 0.5, "name": "spin"]] : [], duration: 1).id("d")
        }
        """
        let view = try openPage(source, width: 200, height: 200, trust: .app)
        view.media = { _, _ in let p = AnimatedProbe(); probes.append(p); return p }
        host(view)
        view.updateNow()
        view.runtime.set("go", .bool(true))
        view.updateNow()
        let probe = try XCTUnwrap(probes.last)
        XCTAssertEqual(probe.applied.count, 1)
        XCTAssertEqual(probe.applied.last?["width"] ?? -1, 18, accuracy: 1e-9)
        XCTAssertTrue(probe.events.isEmpty)
        XCTAssertFalse(view.frameClock.isRunning)
        XCTAssertTrue(view.releaseNative(id: "d") === probe.view)
        view.invalidateMedia { $0 == "diamond" }
        let replacement = try XCTUnwrap(probes.last)
        XCTAssertFalse(replacement === probe)
        XCTAssertEqual(replacement.applied.last?["width"] ?? -1, 18, accuracy: 1e-9)
    }
}
