import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class DocumentEventsTests: VisibleWindowTestCase {
    private let source = """
    state phases = []
    state inputs = []
    on liveScroll(phase, y, id, t) { phases = phases + [[phase, y, id, t > 0]] }
    on windowInput(kind, dx, dy, phase, precise, over, momentum) { inputs = inputs + [[kind, dy, phase, precise, over]] }
    ScrollView {
        VStack(spacing: 0) {
            for i in range(60) { Text("Row \\(i)").frame(height: 40).fillWidth() }
        }
    }.id("feed")
    """

    private func make(_ source: String, trust: LoomTrust = .app) throws -> (LoomMacPageView, NSWindow) {
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 400))
        let view = try openPage(source, width: 300, height: 400, trust: trust)
        window.contentView = view
        view.updateNow()
        return (view, window)
    }

    private func list(_ view: LoomMacPageView, _ name: String) -> [[Value]] {
        (view.runtime.value(of: name)?.asList ?? []).map { $0.asList ?? [] }
    }

    func testProgrammaticScrollsDoNotRunLiveScroll() throws {
        let (view, _) = try make(source)
        view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: 120, animated: false)
        XCTAssertTrue(list(view, "phases").isEmpty)
    }

    func testWindowInputMonitorFollowsTheHandlerAndTheWindow() throws {
        let (view, window) = try make(source)
        let point = CGPoint(x: 50, y: 50)
        click(view, point)
        view.updateNow()
        XCTAssertEqual(list(view, "inputs").count, 1)
        let detached = event(view, .leftMouseDown, point)
        window.contentView = nil
        window.sendEvent(detached)
        XCTAssertEqual(list(view, "inputs").count, 1)
        let (plain, _) = try make("state inputs = []\nText(\"x\")")
        click(plain, point)
        XCTAssertTrue(list(plain, "inputs").isEmpty)
        let (untrusted, _) = try make(source, trust: .user)
        click(untrusted, point)
        XCTAssertTrue(list(untrusted, "inputs").isEmpty)
        window.contentView = view
        click(view, point)
        XCTAssertEqual(list(view, "inputs").count, 2)
    }

    func testWindowInputReportsScrollsOverTheViewWithoutConsumingThem() throws {
        let (view, window) = try make(source)
        let event = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: NSPoint(x: 50, y: 50), modifierFlags: [], timestamp: 0,
                                                     windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        window.sendEvent(event)
        view.updateNow()
        let inputs = list(view, "inputs")
        XCTAssertEqual(inputs.count, 1)
        XCTAssertEqual(inputs.first?.first?.asString, "press")
        XCTAssertEqual(inputs.first?.last, .bool(true))
    }

    private func turnWheel(_ view: LoomMacPageView, _ lines: Int32, at p: CGPoint = CGPoint(x: 100, y: 100)) throws {
        view.scrollWheel(with: wheel(dy: lines, lines: true), at: p)
        XCTAssertFalse(view.fingersRest)
    }

    func testAMouseWheelRunsLiveScrollFromItsFirstStepUntilItRests() throws {
        let (view, _) = try make(source)
        view.frameClock.useManualTime(period: 1.0 / 60)
        try turnWheel(view, 1)
        XCTAssertTrue(list(view, "phases").isEmpty, "a wheel turned at the top scrolls nothing")
        try turnWheel(view, -1)
        try turnWheel(view, -2)
        XCTAssertEqual(list(view, "phases").map { $0.first?.asString }, ["began", "changed", "changed"])
        XCTAssertEqual(list(view, "phases").map { $0[1].asDouble }, [0, 24, 72])
        view.frameClock.advanceManual(to: view.frameClock.frameTarget + 1)
        XCTAssertEqual(list(view, "phases").map { $0.first?.asString }, ["began", "changed", "changed", "ended"])
        XCTAssertFalse(view.fingersRest, "hosts observe gestures only")
    }
}
