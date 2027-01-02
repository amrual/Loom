import AppKit
import XCTest
import LoomApp
@testable import LoomCompiler
@_spi(LoomTools) @testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

private final class UserActionPageEvents: PageEvents {
    func ready(_ page: Page) {}
    func action(_ page: Page, name: String, arguments: [LoomApp.Value]) {}
    func call(_ page: Page, request: Request, library: String, function: String, arguments: [LoomApp.Value]) {}
    func mediaNeeded(_ page: Page, ticket: Ticket, source: String, request: MediaRequest) {}
    func mediaReleased(_ page: Page, ticket: Ticket) {}
    func failed(_ page: Page, failure: PageFailure) {}
}

private final class SyntheticWheel: LoomInputEvent {
    let eventKind: LoomEventKind = .scroll
    var eventWindow: LoomHostWindow?
    let eventPhase: LoomEventPhase
    let eventMomentum: LoomEventPhase = []
    let eventModifiers: LoomModifierFlags = []
    let rawScrollDelta: (x: Double, y: Double, count: Int)
    let timestamp: TimeInterval = 0
    let locationInWindow: CGPoint
    let eventNumber = 0
    let clickCount = 0
    let deltaX: CGFloat = 0
    let deltaY: CGFloat = 0
    let scrollingDeltaX: CGFloat
    let scrollingDeltaY: CGFloat
    let hasPreciseScrollingDeltas = true
    let isDirectionInvertedFromDevice = false
    let magnification: CGFloat = 0
    let rotation: Float = 0
    let keyCode: UInt16 = 0
    let isARepeat = false
    let characters: String? = nil
    let charactersIgnoringModifiers: String? = nil

    init(dx: CGFloat, dy: CGFloat, phase: LoomEventPhase, at location: CGPoint) {
        self.scrollingDeltaX = dx
        self.scrollingDeltaY = dy
        self.eventPhase = phase
        self.locationInWindow = location
        self.rawScrollDelta = (Double(dx), Double(dy), 0)
    }
}

private final class UserActionWindow: NSWindow {
    private static var nextNumber = 20_000
    private let fallbackNumber: Int = {
        nextNumber += 1
        return nextNumber
    }()
    var key = true
    override var windowNumber: Int { let n = super.windowNumber; return n > 0 ? n : fallbackNumber }
    override var isKeyWindow: Bool { key }
}

final class DirectPageUserActionTests: LoomUITestCase {
    private var pages: [Page] = []
    private var savedCapture = LoomPlatformView.pointerCapture
    private var savedActive = LoomPlatformView.appIsActive
    private var savedEventWindow = LoomPlatformView.eventWindow

    override func setUp() {
        super.setUp()
        _ = NSApplication.shared
        savedCapture = LoomPlatformView.pointerCapture
        savedActive = LoomPlatformView.appIsActive
        savedEventWindow = LoomPlatformView.eventWindow
        LoomPlatformView.pointerCapture = LoomPointerCapture(lock: {}, unlock: {})
        LoomPlatformView.appIsActive = { true }
        LoomPlatformView.eventWindow = { [weak self] event in
            if let window = event.eventWindow { return window }
            guard let ns = event as? NSEvent, ns.windowNumber > 0 else { return nil }
            return self?.windows.first { $0.windowNumber == ns.windowNumber }
        }
    }

    override func tearDown() {
        LoomPlatformView.releaseActivePointerLock()
        pages.forEach { $0.close() }
        pages = []
        LoomPlatformView.pointerCapture = savedCapture
        LoomPlatformView.appIsActive = savedActive
        LoomPlatformView.eventWindow = savedEventWindow
        super.tearDown()
    }

    private func makeDirectPage(
        _ source: String,
        libraries: LoomLibraries = LoomLibraries([]),
        trust: LoomTrust = .untrusted,
        size: CGSize = CGSize(width: 300, height: 260)
    ) throws -> (any LoomPageView, LoomMacPageView, UserActionWindow) {
        let doc = try Document(data: LoomCompiler.compile(source, libraries: libraries, trust: trust).encoded())
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = libraries
        var built: LoomMacPageView?
        let events = UserActionPageEvents()
        let destination = Destination { page, _, values, _ in
            let view = LoomMacPageView(page: page, document: doc, context: context, values: values, frame: NSRect(origin: .zero, size: size), images: nil, trust: trust)
            try page.attach(view.session) { _ in }
            built = view
        }
        let page = try Page("user-action-direct", destination, [:], .init(), events)
        pages.append(page)
        let direct = try XCTUnwrap(built)
        let window = UserActionWindow(direct)
        windows.append(window)
        direct.session.activateSources()
        direct.updateNow()
        return (direct, direct, window)
    }

    private func click(_ view: NSView, _ p: CGPoint, time: Double = 0) {
        let down = LoomUITests.event(view, .leftMouseDown, p, at: time)
        let up = LoomUITests.event(view, .leftMouseUp, p, at: time)
        view.mouseDown(with: down)
        view.mouseUp(with: up)
    }

    private func markedClick(_ view: NSView, _ p: CGPoint, time: Double) {
        let down = LoomUITests.event(view, .leftMouseDown, p, at: time)
        let up = LoomUITests.event(view, .leftMouseUp, p, at: time)
        LoomDeveloperInput.mark(down)
        LoomDeveloperInput.mark(up)
        view.mouseDown(with: down)
        view.mouseUp(with: up)
    }

    private func wheel(_ dy: Int32, dx: Int32 = 0, phase: Int64 = 1, view: NSView, at p: CGPoint) throws -> NSEvent {
        let base = LoomUITests.event(view, .mouseMoved, p, clicks: 0, pressure: 0, at: 0)
        let cg = try XCTUnwrap(base.cgEvent?.copy())
        cg.type = .scrollWheel
        cg.setIntegerValueField(.scrollWheelEventIsContinuous, value: 1)
        cg.setIntegerValueField(.scrollWheelEventScrollPhase, value: phase)
        cg.setIntegerValueField(.scrollWheelEventPointDeltaAxis1, value: Int64(dy))
        cg.setIntegerValueField(.scrollWheelEventPointDeltaAxis2, value: Int64(dx))
        cg.setDoubleValueField(.scrollWheelEventFixedPtDeltaAxis1, value: Double(dy))
        cg.setDoubleValueField(.scrollWheelEventFixedPtDeltaAxis2, value: Double(dx))
        return try XCTUnwrap(NSEvent(cgEvent: cg))
    }

    func testRealPressCountsOnceAndNeverTwiceWithOnPressAndOnTap() throws {
        var directSeen: [Bool] = []
        var lib = LoomLibraries([LoomLibrary(name: "probe", summary: "", functions: [
            LoomFunction("note", ["tag"], kind: .action, access: .public, summary: "")
        ])])
        var pageBox: (any LoomPageView)?
        lib.implementAction("probe.note") { _, _ in
            directSeen.append(pageBox?.isHandlingDirectInput == true)
        }
        let source = """
        import probe
        state held = false
        state taps = 0
        state on = false
        VStack(spacing: 8) {
            Button("Tap") {
                taps += 1
                probe.note("button")
            }.frame(width: 120, height: 32).id("btn")
            Rect().frame(width: 120, height: 32).fill("#444444")
                .onPress { held = pressed }
                .onTap {
                    taps += 1
                    probe.note("both")
                }
                .id("both")
            Toggle(isOn: $on).frame(width: 50, height: 30).id("toggle")
        }.padding(10)
        """
        let (pageView, direct, _) = try makeDirectPage(source, libraries: lib)
        pageBox = pageView
        XCTAssertEqual(pageView.userActions, 0)
        XCTAssertEqual(pageView.userActionUptime, 0)
        XCTAssertFalse(pageView.isHandlingDirectInput)

        let btnRect = try XCTUnwrap(pageView.pageRect(id: "btn"))
        click(direct, CGPoint(x: btnRect.midX, y: btnRect.midY))
        XCTAssertEqual(pageView.userActions, 1)
        XCTAssertGreaterThan(pageView.userActionUptime, 0)
        XCTAssertFalse(pageView.isHandlingDirectInput)
        XCTAssertEqual(directSeen, [true])

        let bothRect = try XCTUnwrap(pageView.pageRect(id: "both"))
        click(direct, CGPoint(x: bothRect.midX, y: bothRect.midY))
        XCTAssertEqual(pageView.userActions, 2)
        XCTAssertEqual(pageView.value(of: "taps"), LoomCore.Value.int(2))
        XCTAssertEqual(directSeen, [true, true])

        let toggleRect = try XCTUnwrap(pageView.pageRect(id: "toggle"))
        click(direct, CGPoint(x: toggleRect.midX, y: toggleRect.midY))
        XCTAssertEqual(pageView.userActions, 3)
        XCTAssertEqual(pageView.value(of: "on"), LoomCore.Value.bool(true))

        click(direct, CGPoint(x: btnRect.midX, y: btnRect.midY))
        XCTAssertEqual(pageView.userActions, 4)
        XCTAssertFalse(pageView.isHandlingDirectInput)
    }

    func testAutomationNeverGrantsActivationThenRealClickGrantsExactlyOne() throws {
        for trust in [LoomTrust.untrusted, .user] {
            var calls: [Bool] = []
            var libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "", functions: [
                LoomFunction("note", kind: .action, access: .public, summary: "")
            ])])
            weak var host: LoomMacPageView?
            libraries.implementAction("probe.note") { _, _ in calls.append(host?.isHandlingDirectInput == true) }
            let (page, direct, _) = try makeDirectPage("""
                import probe
                state text = ""
                VStack {
                    Button("Try") { probe.note() }.id("btn")
                    TextField("Type", text: $text).frame(width: 160, height: 32).id("input")
                }
                """, libraries: libraries, trust: trust)
            host = direct
            let button = try XCTUnwrap(page.findTappable("btn"))
            XCTAssertTrue(page.automationTap(button))
            page.tap(button)
            XCTAssertTrue(page.automationTap("btn"))
            XCTAssertTrue(page.automationType("a", into: "input"))
            direct.updateNow()
            XCTAssertEqual(page.value(of: "text"), .string("a"))
            XCTAssertEqual(calls, [false, false, false])
            XCTAssertEqual(page.userActions, 0)
            XCTAssertEqual(page.userActionUptime, 0)
            let rect = try XCTUnwrap(page.pageRect(id: "btn"))
            click(direct, CGPoint(x: rect.midX, y: rect.midY))
            XCTAssertEqual(calls, [false, false, false, true])
            XCTAssertEqual(page.userActions, 1)
        }
    }

    func testNonPressEventsAndDeveloperToolsNeverCountOnUntrustedDirectPage() throws {
        var directObserved = false
        var publishSource: ((LoomCore.Value) -> Void)?
        var lib = LoomLibraries([LoomLibrary(name: "probe", summary: "", functions: [
            LoomFunction("note", ["tag"], kind: .action, access: .public, summary: ""),
            LoomFunction("feed", kind: .source, access: .public, summary: "")
        ])])
        var pageBox: (any LoomPageView)?
        lib.implementAction("probe.note") { _, _ in
            if pageBox?.isHandlingDirectInput == true { directObserved = true }
        }
        lib.implementSource("probe.feed") { _, _, publish in
            publishSource = publish
            publish(.int(1))
            return {}
        }
        let source = """
        import probe
        state feed = 0 from probe.feed()
        state count = 0
        state hovered = false
        state scrolled = 0.0
        state paged = 0
        state keys = ""
        on ping() {
            count += 1
            probe.note("ping")
        }
        on key(code) {
            keys = keys + code
            probe.note("key")
        }
        on startTimer() {
            after(0.01) {
                count += 1
                probe.note("timer")
            }
        }
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 300, height: 260).fill("#222222").id("bg")
            VStack(spacing: 4) {
                Button("Tap") {
                    count += 1
                    probe.note("tap")
                }.frame(width: 100, height: 28).id("btn")
                Rect().frame(width: 100, height: 28).fill("#444444")
                    .onHover { hovered = hovering; probe.note("hover") }
                    .onScroll { scrolled = scrolled + dy; probe.note("scroll") }
                    .id("hoverScroll")
                Pager(selection: paged) {
                    Rect().frame(width: 120, height: 40).fill("#333333")
                    Rect().frame(width: 120, height: 40).fill("#555555")
                }.onChange { paged = newValue; probe.note("pager") }.frame(width: 120, height: 40).id("pager")
                Rect().frame(width: 100, height: 28).fill("#666666")
                    .onLook { count += 1; probe.note("look") }
                    .id("looker")
            }.padding(8)
        }
        """
        let (pageView, direct, _) = try makeDirectPage(source, libraries: lib)
        pageBox = pageView
        direct.routesKeys = true
        direct.routesShortcutKeys = true
        direct.inputCaptureHint = "Press Esc to exit"
        XCTAssertEqual(pageView.userActions, 0)

        click(direct, CGPoint(x: 280, y: 240))
        XCTAssertEqual(pageView.userActions, 0)

        let hoverRect = try XCTUnwrap(pageView.pageRect(id: "hoverScroll"))
        direct.mouseMoved(with: LoomUITests.event(direct, .mouseMoved, CGPoint(x: hoverRect.midX, y: hoverRect.midY), clicks: 0, pressure: 0, at: 0))
        direct.updateNow()
        XCTAssertEqual(pageView.userActions, 0)

        direct.scrollWheel(with: try wheel(-12, view: direct, at: CGPoint(x: hoverRect.midX, y: hoverRect.midY)))
        direct.updateNow()
        XCTAssertEqual(pageView.userActions, 0)

        let pagerRect = try XCTUnwrap(pageView.pageRect(id: "pager"))
        let pagerPoint = direct.convert(CGPoint(x: pagerRect.midX, y: pagerRect.midY), to: nil)
        _ = pageView.pagerWheel(SyntheticWheel(dx: 0, dy: 0, phase: .began, at: pagerPoint))
        _ = pageView.pagerWheel(SyntheticWheel(dx: -60, dy: 0, phase: .changed, at: pagerPoint))
        _ = pageView.pagerWheel(SyntheticWheel(dx: -60, dy: 0, phase: .changed, at: pagerPoint))
        _ = pageView.pagerWheel(SyntheticWheel(dx: 0, dy: 0, phase: .ended, at: pagerPoint))
        direct.updateNow()
        XCTAssertEqual(pageView.value(of: "paged"), LoomCore.Value.int(1))
        XCTAssertEqual(pageView.userActions, 0)

        XCTAssertTrue(pageView.dispatch("ping"))
        direct.updateNow()
        XCTAssertEqual(pageView.userActions, 0)

        XCTAssertTrue(pageView.dispatch("startTimer"))
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.05))
        direct.updateNow()
        XCTAssertEqual(pageView.userActions, 0)

        pageView.set("count", .int(50))
        pageView.publish("count", .int(51))
        publishSource?(.int(99))
        direct.updateNow()
        XCTAssertEqual(pageView.userActions, 0)

        direct.setFrameSize(NSSize(width: 340, height: 280))
        direct.updateNow()
        XCTAssertEqual(pageView.userActions, 0)

        XCTAssertTrue(pageView.automationTap("btn"))
        direct.updateNow()
        XCTAssertEqual(pageView.userActions, 0)

        XCTAssertTrue(pageView.automationKey("return"))
        direct.updateNow()
        XCTAssertEqual(pageView.userActions, 0)

        let btnRect = try XCTUnwrap(pageView.pageRect(id: "btn"))
        LoomDeveloperInput.perform {
            click(direct, CGPoint(x: btnRect.midX, y: btnRect.midY))
        }
        XCTAssertEqual(pageView.userActions, 0)

        markedClick(direct, CGPoint(x: btnRect.midX, y: btnRect.midY), time: ProcessInfo.processInfo.systemUptime)
        XCTAssertEqual(pageView.userActions, 0)

        let lookRect = try XCTUnwrap(pageView.pageRect(id: "looker"))
        LoomDeveloperInput.perform {
            click(direct, CGPoint(x: lookRect.midX, y: lookRect.midY))
        }
        XCTAssertFalse(direct.pointerLocked)
        XCTAssertEqual(pageView.userActions, 0)

        XCTAssertFalse(directObserved)
        XCTAssertEqual(pageView.userActionUptime, 0)
        XCTAssertFalse(pageView.isHandlingDirectInput)
    }

    func testUntrustedDirectPagePaymentGateRefusesWithoutFreshSingleClick() throws {
        var now = { ProcessInfo.processInfo.systemUptime }
        let actionWindow = 0.05
        var lastPayAction: UInt64 = 0
        var results: [Bool] = []
        var pageBox: (any LoomPageView)?

        func attemptPayment() {
            guard let view = pageBox else { results.append(false); return }
            let actions = view.userActions
            guard actions > 0, actions != lastPayAction, now() - view.userActionUptime <= actionWindow else {
                results.append(false)
                return
            }
            lastPayAction = actions
            results.append(true)
        }

        var lib = LoomLibraries([LoomLibrary(name: "pay", summary: "", functions: [
            LoomFunction("ask", kind: .action, access: .public, summary: "")
        ])])
        lib.implementAction("pay.ask") { _, _ in attemptPayment() }

        let source = """
        import pay
        state held = false
        on silentPay() { pay.ask() }
        VStack(spacing: 8) {
            Button("Pay Once") {
                pay.ask()
            }.frame(width: 140, height: 32).id("payOnce")
            Button("Pay Twice") {
                pay.ask()
                pay.ask()
            }.frame(width: 140, height: 32).id("payTwice")
            Rect().frame(width: 140, height: 32).fill("#333333")
                .onPress { held = pressed; if pressed { pay.ask() } }
                .onTap { pay.ask() }
                .id("pressAndTap")
        }.padding(10)
        """
        let (pageView, direct, _) = try makeDirectPage(source, libraries: lib)
        pageBox = pageView

        XCTAssertTrue(pageView.dispatch("silentPay"))
        XCTAssertEqual(results, [false])

        XCTAssertTrue(pageView.automationTap("payOnce"))
        XCTAssertEqual(results, [false, false])

        let payOnceRect = try XCTUnwrap(pageView.pageRect(id: "payOnce"))
        LoomDeveloperInput.perform {
            click(direct, CGPoint(x: payOnceRect.midX, y: payOnceRect.midY))
        }
        XCTAssertEqual(results, [false, false, false])

        markedClick(direct, CGPoint(x: payOnceRect.midX, y: payOnceRect.midY), time: ProcessInfo.processInfo.systemUptime)
        XCTAssertEqual(results, [false, false, false, false])

        click(direct, CGPoint(x: payOnceRect.midX, y: payOnceRect.midY))
        XCTAssertEqual(results, [false, false, false, false, true])

        XCTAssertTrue(pageView.dispatch("silentPay"))
        XCTAssertEqual(results, [false, false, false, false, true, false])

        let payTwiceRect = try XCTUnwrap(pageView.pageRect(id: "payTwice"))
        click(direct, CGPoint(x: payTwiceRect.midX, y: payTwiceRect.midY))
        XCTAssertEqual(results, [false, false, false, false, true, false, true, false])

        let pressAndTapRect = try XCTUnwrap(pageView.pageRect(id: "pressAndTap"))
        click(direct, CGPoint(x: pressAndTapRect.midX, y: pressAndTapRect.midY))
        XCTAssertEqual(results, [false, false, false, false, true, false, true, false, true, false])

        let actionsBeforeExpiry = pageView.userActions
        click(direct, CGPoint(x: payOnceRect.midX, y: payOnceRect.midY))
        XCTAssertEqual(pageView.userActions, actionsBeforeExpiry + 1)
        lastPayAction = 0
        now = { pageView.userActionUptime + actionWindow + 0.01 }
        XCTAssertTrue(pageView.dispatch("silentPay"))
        XCTAssertEqual(results.last, false)
    }
}
