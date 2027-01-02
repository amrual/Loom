import XCTest
import LoomCompiler
@testable import LoomCore
@testable import LoomUI
@testable import LoomDesktop
@testable import LoomNavigation
@testable import LoomRenderer

final class LedPageHostTests: XCTestCase {
    private let size = CGSize(width: 400, height: 300)
    private var window: LoomViewWindow!, stage: DesktopStage!

    override func setUp() {
        super.setUp()
        DesktopStage.install()
    }

    override func tearDown() {
        (window, stage) = (nil, nil)
        (Desktop.stage, Desktop.screen) = (nil, nil)
        super.tearDown()
    }

    private func show(_ view: LoomHostView) throws {
        window = LoomViewWindow(size: size)
        window.root.addSubview(view)
        stage = try DesktopStage(window, title: "Loom")
        stage.show()
        (Desktop.stage, Desktop.screen) = (stage, stage.screen)
        stage.arrange(in: size, scale: 1, time: 0)
        _ = stage.screen.frame(size, scale: 1, time: 0)
    }

    private func offer(_ kind: UInt8, _ head: [UInt8], _ words: [UInt32], _ numbers: [Double]) -> UInt8 {
        offered([kind] + head + words.flatMap { word in (0 ..< 4).map { UInt8(truncatingIfNeeded: word >> ($0 * 8)) } }
            + numbers.flatMap { number in (0 ..< 8).map { UInt8(truncatingIfNeeded: number.bitPattern >> ($0 * 8)) } }).flags
    }

    private func wheel(_ dx: Double, _ dy: Double, precise: Bool = true, ends: Bool = true) -> Bool {
        let flags = offer(1, [0, precise ? 1 : 0], [0], [40, 20, dx, dy])
        if precise, ends { _ = offer(1, [2, 1], [0], [40, 20, 0, 0]) }
        return flags & 1 != 0
    }

    private func page(_ source: String = "Rect().fillWidth().fillHeight()") throws -> LoomView {
        LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 80, height: 40), trust: .app)
    }

    func testAnEventTheHostPassesOnIsNotTakenFromThePage() throws {
        let around = try page(), row = try page()
        try show(row)
        var passes = true
        around.frame = CGRect(x: 0, y: 0, width: 80, height: 40)
        row.onHostPrimaryPointer = { event, _ in
            if passes { around.deliver(event) }
            return true
        }
        row.onHostScrollWheel = { event in
            if passes { around.deliver(event) }
            return true
        }
        func press() -> UInt8 {
            let flags = offer(0, [], [1, 0, 1, 0], [40, 20])
            _ = offer(0, [], [2, 0, 1, 0], [40, 20])
            return flags
        }
        XCTAssertEqual(press() & 3, 0)
        XCTAssertFalse(wheel(0, 10))
        passes = false
        XCTAssertEqual(press() & 1, 1)
        XCTAssertTrue(wheel(0, 10))
    }

    func testAPressPassedOnOutsideAnOfferIsHandedOnByTheEngine() throws {
        let around = try page(), row = try page()
        around.frame = CGRect(x: 0, y: 0, width: 80, height: 40)
        try show(around)
        around.addSubview(row)
        var pressed: LoomInputEvent?
        row.onHostPrimaryPointer = { event, _ in pressed = pressed ?? event; return false }
        _ = offer(0, [], [1, 0, 1, 0], [40, 20])
        around.deliver(try XCTUnwrap(pressed))
        XCTAssertEqual(LoomPointerLockBridge.passPress(0), row.runtime.handle?.id)
        XCTAssertEqual(LoomPointerLockBridge.passPress(0), 0)
    }

    func testTheHostEndsThePointerLockTheEngineHolds() throws {
        let row = try page(), other = try page()
        try show(row)
        window.root.addSubview(other)
        let held = try XCTUnwrap(row.runtime.handle?.id)
        func lock() { XCTAssertNotNil(LoomPointerLockBridge.begin(page: held, window: 1, at: .zero, time: 1, scale: 1, system: false, locked: true)) }
        lock()
        XCTAssertTrue(row.pointerLocked)
        XCTAssertFalse(other.pointerLocked)
        other.releasePointerLock()
        XCTAssertTrue(row.pointerLocked)
        row.releasePointerLock()
        XCTAssertFalse(row.pointerLocked)
        lock()
        row.focusChanged(false)
        XCTAssertFalse(row.pointerLocked)
        lock()
        LoomPlatformView.releaseActivePointerLock()
        XCTAssertFalse(row.pointerLocked)
    }

    func testARefusedDirectionStaysFromThePageAndGoesToTheViewsAround() throws {
        let around = try page(), holder = LoomHostView(frame: CGRect(x: 0, y: 0, width: 80, height: 40)), row = try page()
        holder.addSubview(row)
        around.addSubview(holder)
        try show(around)
        var asked: [CGFloat] = [], heard = 0
        around.onHostScrollWheel = { _ in heard += 1; return false }
        row.allowsRevealDirection = { asked.append($0); return $0 > 0 }
        XCTAssertTrue(wheel(-10, 0))
        XCTAssertEqual(asked, [-10])
        XCTAssertGreaterThan(heard, 0)
        XCTAssertFalse(wheel(10, 0))
        XCTAssertFalse(wheel(-3, 10))
        XCTAssertTrue(wheel(1, 0, precise: false))
        XCTAssertFalse(wheel(-1, 0, precise: false))
    }

    func testARowThatAsksForASidewaysStartIsNotSwipedByATurningGesture() throws {
        let row = try page()
        try show(row)
        row.requiresHorizontalRevealStart = true
        XCTAssertFalse(wheel(0, 10, ends: false))
        XCTAssertTrue(wheel(-10, 0))
        XCTAssertFalse(wheel(-10, 0, ends: false))
        XCTAssertFalse(wheel(-10, 2))
    }

    func testAClaimedRevealIsToldToTheHostAndNotAskedAboutTheWheel() throws {
        let row = try page("""
        ScrollView { VStack(spacing: 0) {
            Rect().fill("#00aaff").frame(height: 40).fillWidth().reveal(trailing: [["id": "pin", "title": "Pin", "color": "#00aa00"]]) { }
        } }
        """)
        try show(row)
        var asked = 0, claimed = 0
        row.shouldScroll = { _ in asked += 1; return true }
        row.onClaimedRevealScroll = { _ in claimed += 1 }
        XCTAssertFalse(wheel(-30, 0, ends: false))
        XCTAssertEqual([asked, claimed], [1, 0])
        let screen = try XCTUnwrap(row.surface as? Screen)
        for phase in [1, 4] {
            _ = screen.inputRustPage(at: CGPoint(x: 40, y: 20), events: [[.int(3), .double(40), .double(20), .double(-30), .double(0), .int(phase), .int(0), .bool(true), .int(0), .bool(true)]])
        }
        XCTAssertFalse(wheel(-10, 0, ends: false))
        XCTAssertTrue(row.isTrackingReveal)
        XCTAssertEqual([asked, claimed], [1, 1])
    }

    func testAFingerScrollIsKnownAsOneUntilItEndsAndNeitherRestsNorHovers() throws {
        let row = try page()
        try show(row)
        let endsAtRest = Screen.endsScrollAtRest
        defer { Screen.endsScrollAtRest = endsAtRest }
        Screen.endsScrollAtRest = true
        var phases: [LoomEventPhase] = []
        row.onHostScrollWheel = { phases.append($0.eventPhase); return true }
        let screen = stage.screen
        func turn(_ turn: UInt8, _ source: UInt8) { _ = offer(1, [turn, source], [0], [40, 20, 0, turn < 2 ? -10 : 0]) }
        func rests(_ source: UInt8) -> Bool {
            screen.clock.advance(to: screen.clock.now + 1)
            turn(0, source)
            return phases.last == .began
        }
        func hovers() -> Bool {
            screen.stirred = true
            screen.hoverAfterScroll(CGPoint(x: 40, y: 20))
            return !screen.stirred
        }
        for (source, isFinger) in [(UInt8(3), true), (1, false), (2, false), (7, false), (0, false)] {
            turn(0, source)
            XCTAssertEqual(screen.scrollingByTouch, isFinger, "\(source)")
            XCTAssertEqual(hovers(), !isFinger, "\(source)")
            if source != 0 && source != 2 { XCTAssertEqual(rests(source), !isFinger, "\(source)") }
            turn(2, 1)
            XCTAssertFalse(screen.scrollingByTouch)
        }
        turn(0, 3)
        turn(3, 1)
        XCTAssertFalse(screen.scrollingByTouch)
        turn(0, 3)
        _ = offer(0, [], [0, 0, 0, 0], [40, 20])
        XCTAssertFalse(screen.scrollingByTouch)
        turn(3, 1)
        _ = offer(1, [0, 3], [0], [40, 20, 0])
        XCTAssertFalse(screen.scrollingByTouch)
    }
}
