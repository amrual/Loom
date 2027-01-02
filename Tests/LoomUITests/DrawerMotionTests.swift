import LoomCompiler
import LoomCore
@_spi(LoomTools) @testable import LoomUI
import AppKit
import XCTest

final class DrawerMotionTests: XCTestCase {
    private final class Monitor: LoomEventMonitor {
        let kinds: Set<LoomEventKind>
        let consumes: (LoomInputEvent) -> Bool
        private(set) var isCancelled = false

        init(_ kinds: Set<LoomEventKind>, _ consumes: @escaping (LoomInputEvent) -> Bool) { (self.kinds, self.consumes) = (kinds, consumes) }
        func cancel() { isCancelled = true }
    }

    private final class Input: LoomInputHost {
        private let system = LoomAppKitInput()
        private(set) var monitors: [Monitor] = []
        var modifiers: LoomModifierFlags { [] }
        var isActive: Bool { true }
        var reducesMotion: Bool { true }
        var reducesTransparency: Bool { false }

        func onAccessibilityChange(_ action: @escaping () -> Void) -> LoomEventMonitor { system.onAccessibilityChange(action) }
        func hasModal(over window: LoomHostWindow) -> Bool { false }
        func capturePointer(in window: LoomHostWindow, lost: @escaping () -> Void) -> LoomEventMonitor { system.capturePointer(in: window, lost: lost) }
        func onDeactivation(_ action: @escaping () -> Void) -> LoomEventMonitor { system.onDeactivation(action) }
        func monitor(_ kinds: Set<LoomEventKind>, _ consumes: @escaping (LoomInputEvent) -> Bool) -> LoomEventMonitor {
            let monitor = Monitor(kinds, consumes)
            monitors.append(monitor)
            return monitor
        }
    }

    private var savedReduce: (() -> Bool)?

    override func setUp() {
        super.setUp()
        savedReduce = LoomDrawer.reducesMotion
    }

    override func tearDown() {
        if let savedReduce { LoomDrawer.reducesMotion = savedReduce }
        super.tearDown()
    }

    private func assertScrim(_ drawer: LoomDrawer, duration: Double, from start: Double, to end: Double, curve: LoomTiming?, line: UInt = #line) throws {
        let layer = try XCTUnwrap(drawer.view.attachmentLayer(id: "scrim"), line: line)
        guard let curve else {
            XCTAssertNil(layer.animation(forKey: "opacity"), line: line)
            return
        }
        let fade = try XCTUnwrap(layer.animation(forKey: "opacity") as? CAKeyframeAnimation, line: line)
        XCTAssertEqual(fade.duration, duration, accuracy: 0.001, line: line)
        let timing = LoomTimingCurve(curve)
        for step in 0...10 {
            let t = Double(step) / 10
            let expected = start + (end - start) * timing.value(at: t)
            XCTAssertEqual(DesktopMotionTests.sample(fade, at: t), expected, accuracy: 0.003, line: line)
        }
    }

    private func describeSlide(_ drawer: LoomDrawer, line: UInt = #line) throws -> String {
        guard let animation = try XCTUnwrap(drawer.content.layer, line: line).animation(forKey: "position") else { return "none" }
        let basic = try XCTUnwrap(animation as? CABasicAnimation, line: line)
        XCTAssertTrue(type(of: basic) == CABasicAnimation.self, line: line)
        XCTAssertFalse(basic.isAdditive, line: line)
        XCTAssertTrue(basic.isRemovedOnCompletion, line: line)
        XCTAssertEqual(basic.speed, 1, line: line)
        XCTAssertEqual(basic.timeOffset, 0, line: line)
        XCTAssertEqual(basic.fillMode, .removed, line: line)
        var points: [String] = []
        for index in 1...2 {
            var point: [Float] = [0, 0]
            try XCTUnwrap(basic.timingFunction, line: line).getControlPoint(at: index, values: &point)
            points += point.map { String(format: "%.2f", $0) }
        }
        let from = try XCTUnwrap((basic.fromValue as? NSValue)?.pointValue, line: line)
        let to = try XCTUnwrap((basic.toValue as? NSValue)?.pointValue, line: line)
        let delta = String(format: "%.2f", from.x - to.x)
        return "position \(String(format: "%.3f", basic.duration)) \(points.joined(separator: ",")) \(delta)"
    }

    private func verify(_ curve: String?, _ milliseconds: Double?, expectedDuration: Double, slideCurves: [String], scrimCurves: [LoomTiming?], rightToLeft: Bool = false, reduces: Bool = false, line: UInt = #line) throws {
        LoomDrawer.reducesMotion = { reduces }
        let parent = LoomHostView(frame: CGRect(x: 0, y: 0, width: 800, height: 500))
        let page = openPage(document: try LoomCompiler.compile("VStack { Text(\"Menu\") }"), frame: .zero, trust: .user, rendersInitially: false)
        let drawer = LoomDrawer(content: page, motion: .named(curve, milliseconds: milliseconds))
        drawer.rightToLeft = rightToLeft
        drawer.present(in: parent)
        XCTAssertNil(drawer.view.window, line: line)
        let dur = String(format: "%.3f", expectedDuration)
        let enterDelta = String(format: "%.2f", rightToLeft ? 304.0 : -304.0)
        let exitDelta = String(format: "%.2f", rightToLeft ? -304.0 : 304.0)
        if scrimCurves[0] == nil {
            XCTAssertEqual(try describeSlide(drawer, line: line), "none", line: line)
        } else {
            XCTAssertEqual(try describeSlide(drawer, line: line), "position \(dur) \(slideCurves[0]) \(enterDelta)", line: line)
        }
        try assertScrim(drawer, duration: expectedDuration, from: 0, to: 0.32, curve: scrimCurves[0], line: line)
        let settled = Date().timeIntervalSince1970 + max(0.5, expectedDuration + 0.1)
        _ = try XCTUnwrap(drawer.view as? LoomMacPageView).display.advance(to: settled)
        drawer.dismiss()
        if scrimCurves[1] == nil {
            XCTAssertEqual(try describeSlide(drawer, line: line), "none", line: line)
            XCTAssertNil(drawer.view.superview, line: line)
        } else {
            XCTAssertEqual(try describeSlide(drawer, line: line), "position \(dur) \(slideCurves[1]) \(exitDelta)", line: line)
            try assertScrim(drawer, duration: expectedDuration, from: 0.32, to: 0, curve: scrimCurves[1], line: line)
        }
        drawer.removeImmediately()
    }

    func testEveryCurveSlidesAndDimsWithItsOwnTiming() throws {
        let easeIn = "0.42,0.00,1.00,1.00", easeOut = "0.00,0.00,0.58,1.00", both = "0.42,0.00,0.58,1.00", circ = "0.00,0.55,0.45,1.00"
        let easeOutCirc = LoomTiming.bezier(0, 0.55, 0.45, 1)
        try verify(nil, nil, expectedDuration: 0.23, slideCurves: [easeOut, easeIn], scrimCurves: [.named("easeOut"), .named("easeIn")])
        try verify("easeOut", 200, expectedDuration: 0.2, slideCurves: [easeOut, easeOut], scrimCurves: [.named("easeOut"), .named("easeOut")])
        try verify("easeInOut", 300, expectedDuration: 0.3, slideCurves: [both, both], scrimCurves: [.named("easeInOut"), .named("easeInOut")])
        try verify("easeOutCirc", 200, expectedDuration: 0.2, slideCurves: [circ, circ], scrimCurves: [easeOutCirc, .named("linear")])
    }

    func testTheDesktopCurveInBothDirections() throws {
        let enter = "0.16,0.72,0.24,1.00", exit = "0.40,0.00,0.80,0.40"
        let desktopEnter = LoomTiming.bezier(0.16, 0.72, 0.24, 1), desktopExit = LoomTiming.bezier(0.4, 0, 0.8, 0.4)
        try verify("desktop", 250, expectedDuration: 0.25, slideCurves: [enter, exit], scrimCurves: [desktopEnter, desktopExit])
        try verify("desktop", 250, expectedDuration: 0.25, slideCurves: [enter, exit], scrimCurves: [desktopEnter, desktopExit], rightToLeft: true)
    }

    func testReducedMotionAndNoDurationPlayNothing() throws {
        try verify("desktop", 250, expectedDuration: 0, slideCurves: [], scrimCurves: [nil, nil], reduces: true)
        try verify("desktop", 0, expectedDuration: 0, slideCurves: [], scrimCurves: [nil, nil])
    }

    func testKeysAreWatchedWhileTheDrawerIsOpen() throws {
        let saved = LoomPlatformView.input, input = Input()
        LoomPlatformView.input = input
        defer { LoomPlatformView.input = saved }
        LoomDrawer.reducesMotion = { true }
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 800, height: 500))
        defer { window.close() }
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 800, height: 500))
        window.contentView = root
        let page = openPage(document: try LoomCompiler.compile("VStack { Text(\"Menu\") }"), frame: .zero, trust: .user, rendersInitially: false)
        let drawer = LoomDrawer(content: page)
        var dismissed = 0
        drawer.onDismiss = { dismissed += 1 }
        XCTAssertTrue(input.monitors.isEmpty)
        drawer.present(in: root)
        XCTAssertFalse(window.isVisible)
        XCTAssertEqual(input.monitors.map(\.kinds), [[.keyDown]])
        let monitor = try XCTUnwrap(input.monitors.first)
        func key(_ code: UInt16, _ characters: String, _ flags: NSEvent.ModifierFlags = [], in number: Int? = nil) throws -> NSEvent {
            try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: number ?? window.windowNumber, context: nil,
                                           characters: characters, charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code))
        }
        XCTAssertTrue(monitor.consumes(try key(0, "a")))
        XCTAssertFalse(monitor.consumes(try key(40, "k", .command)))
        XCTAssertFalse(monitor.consumes(try key(0, "a", in: 0)))
        XCTAssertFalse(monitor.isCancelled)
        XCTAssertTrue(monitor.consumes(try key(53, "\u{1b}")))
        XCTAssertTrue(monitor.isCancelled)
        XCTAssertEqual(dismissed, 1)
        XCTAssertNil(drawer.view.superview)
        XCTAssertEqual(input.monitors.count, 1)
    }
}
