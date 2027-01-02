import AppKit
import XCTest
import LoomApp
@testable import LoomCompiler
@_spi(LoomTools) @testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

private final class PointerLockWindow: NSWindow {
    private static var nextNumber = 10_000
    private let fallbackNumber: Int = {
        nextNumber += 1
        return nextNumber
    }()
    var key = true
    var shown = true
    override var windowNumber: Int { let n = super.windowNumber; return n > 0 ? n : fallbackNumber }
    override var isKeyWindow: Bool { key }
    override var occlusionState: NSWindow.OcclusionState { shown ? [.visible] : [] }
}

final class PointerLockTests: LoomUITestCase {
    private var locks = 0
    private var unlocks = 0
    private var savedCapture = LoomPlatformView.pointerCapture
    private var savedActive = LoomPlatformView.appIsActive
    private var savedEventWindow = LoomPlatformView.eventWindow
    private var pages: [Page] = []

    override func setUp() {
        super.setUp()
        _ = NSApplication.shared
        savedCapture = LoomPlatformView.pointerCapture
        savedActive = LoomPlatformView.appIsActive
        savedEventWindow = LoomPlatformView.eventWindow
        LoomPlatformView.pointerCapture = LoomPointerCapture(lock: { [weak self] in self?.locks += 1 }, unlock: { [weak self] in self?.unlocks += 1 })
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
        XCTAssertEqual(locks, unlocks)
        super.tearDown()
    }

    private let source = """
    state lookX = 0.0
    state lookY = 0.0
    state calls = 0
    state isLocked = false
    state taps = 0
    state scrolled = 0.0
    state keys = ""
    state gone = false
    state off = false
    on key(code) { keys = keys + code + "," }
    on poke() { lookX = lookX + 1 }
    ZStack(alignment: .topLeading) {
        if !gone {
            Rect().frame(width: 300, height: 200).fill("#333333")
                .onLook {
                    lookX = lookX + dx
                    lookY = lookY + dy
                    calls += 1
                    isLocked = locked
                }
                .onTap { taps += 1 }
                .onScroll { scrolled = scrolled + dy }
                .disabled(off)
                .id("scene")
        }
        Button("Pause") { taps += 100 }.frame(width: 60, height: 24).id("pause")
    }
    """

    private func makeDirectView(_ text: String? = nil, libraries: LoomLibraries? = nil,
                                size: CGSize = CGSize(width: 300, height: 200)) throws -> (LoomMacPageView, PointerLockWindow) {
        let doc = try Document(data: LoomCompiler.compile(text ?? source, libraries: libraries, trust: .untrusted).encoded())
        var context = LoomUIContext(theme: .light, localize: { $0 })
        if let libraries { context.libraries = libraries }
        var built: LoomMacPageView?
        let destination = Destination { page, _, values, _ in
            let view = LoomMacPageView(page: page, document: doc, context: context, values: values, frame: NSRect(origin: .zero, size: size), images: nil, trust: .untrusted)
            try page.attach(view.session)
            built = view
        }
        let page = try Page("pointer-lock-direct", destination, [:], .init(), nil)
        pages.append(page)
        let view = try XCTUnwrap(built)
        view.routesKeys = true
        view.inputCaptureHint = "Press Esc to exit"
        let window = PointerLockWindow(view)
        windows.append(window)
        if libraries != nil { view.session.activateSources() }
        view.updateNow()
        return (view, window)
    }

    private func mouse(_ type: NSEvent.EventType, _ view: NSView, _ p: CGPoint, modifiers: NSEvent.ModifierFlags = []) throws -> NSEvent { LoomUITests.event(view, type, p, flags: modifiers, at: 0) }

    private func click(_ view: NSView, _ p: CGPoint = CGPoint(x: 150, y: 120), modifiers: NSEvent.ModifierFlags = []) throws {
        view.mouseDown(with: try mouse(.leftMouseDown, view, p, modifiers: modifiers))
        view.mouseUp(with: try mouse(.leftMouseUp, view, p, modifiers: modifiers))
    }

    private func move(_ dx: Int64, _ dy: Int64, _ type: CGEventType = .mouseMoved) throws -> NSEvent {
        let cg = try XCTUnwrap(CGEvent(mouseEventSource: nil, mouseType: type, mouseCursorPosition: .zero, mouseButton: .left))
        cg.setIntegerValueField(.mouseEventDeltaX, value: dx)
        cg.setIntegerValueField(.mouseEventDeltaY, value: dy)
        return try XCTUnwrap(NSEvent(cgEvent: cg))
    }

    private func key(_ code: UInt16, _ text: String, modifiers: NSEvent.ModifierFlags = [], window: NSWindow) throws -> NSEvent {
        try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: modifiers, timestamp: 0, windowNumber: window.windowNumber,
                                       context: nil, characters: text, charactersIgnoringModifiers: text, isARepeat: false, keyCode: code))
    }

    private func number(_ view: any LoomPageView, _ name: String) -> Double {
        view.value(of: name)?.asDouble ?? .nan
    }

    private func lockedDirectView(_ text: String? = nil) throws -> (LoomMacPageView, PointerLockWindow) {
        let (view, window) = try makeDirectView(text)
        try click(view)
        XCTAssertTrue(view.pointerLocked)
        return (view, window)
    }

    func testTheCaptureHintDrawsItsTextUprightInTheMiddle() throws {
        let (view, _) = try lockedDirectView()
        let pill = try XCTUnwrap(view.captureHintPill?.layer), label = try XCTUnwrap(pill.sublayers?.first)
        let fade = try XCTUnwrap(pill.animation(forKey: "fade") as? CAKeyframeAnimation)
        XCTAssertEqual(fade.keyPath, "opacity")
        XCTAssertEqual(fade.duration, 2.8)
        XCTAssertEqual(fade.keyTimes?.map(\.doubleValue), [0, 0.15 / 2.8, 2.5 / 2.8, 1])
        XCTAssertEqual(fade.values as? [Double], [0, 1, 1, 0])
        let ink = view.theme.color(nil, default: "background"), scale = label.contentsScale
        let caption = LoomCoreTextBackend.Label(try XCTUnwrap(view.inputCaptureHint), font: LoomFont.systemFont(ofSize: 12, weight: .medium), color: ink)
        let plan = LoomPointerLockBridge.hintLayout(text: caption.size, width: view.bounds.width, top: 0)
        XCTAssertEqual(pill.bounds.size, plan.frame.size)
        XCTAssertEqual(pill.cornerRadius, plan.frame.height / 2)
        XCTAssertEqual(label.frame, plan.label)
        let drawn = NSBitmapImageRep(cgImage: label.contents as! CGImage)
        let width = Int(plan.label.width * scale), height = Int(plan.label.height * scale)
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: 0,
                                              space: try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB)), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.scaleBy(x: scale, y: scale)
        NSGraphicsContext.saveGraphicsState()
        NSGraphicsContext.current = NSGraphicsContext(cgContext: context, flipped: false)
        caption.draw(at: .zero)
        NSGraphicsContext.restoreGraphicsState()
        let expected = NSBitmapImageRep(cgImage: try XCTUnwrap(context.makeImage()))
        XCTAssertEqual(drawn.pixelsWide, width)
        XCTAssertEqual(drawn.pixelsHigh, height)
        XCTAssertEqual(drawn.tiffRepresentation, expected.tiffRepresentation)
        XCTAssertTrue((0..<height).contains { y in (0..<width).contains { x in (drawn.colorAt(x: x, y: y)?.alphaComponent ?? 0) > 0.5 } })
    }

    private func checkCaptureRequirements(_ view: LoomMacPageView, _ window: PointerLockWindow) throws {
        window.key = false
        try click(view)
        XCTAssertFalse(view.pointerLocked)
        window.key = true

        LoomPlatformView.appIsActive = { false }
        try click(view)
        XCTAssertFalse(view.pointerLocked)
        LoomPlatformView.appIsActive = { true }

        try click(view, modifiers: .control)
        try click(view, modifiers: .command)
        try click(view, modifiers: .option)
        XCTAssertFalse(view.pointerLocked)

        let taps = number(view, "taps")
        try click(view, CGPoint(x: 20, y: 10))
        XCTAssertFalse(view.pointerLocked)
        XCTAssertEqual(number(view, "taps"), taps + 100, accuracy: 0.001)

        view.inputCaptureHint = nil
        try click(view)
        XCTAssertFalse(view.pointerLocked)
        view.inputCaptureHint = "Press Esc to exit"

        view.acceptsFocus = false
        window.makeFirstResponder(nil)
        try click(view)
        XCTAssertFalse(view.pointerLocked)
        view.acceptsFocus = true
    }

    func testThePointerIsNeverLockedWithoutAUserClickInAKeyActiveWindow() throws {
        let (view, window) = try makeDirectView()
        _ = view.handle("poke")
        view.updateNow()
        XCTAssertEqual(number(view, "lookX"), 1, accuracy: 0.001)
        XCTAssertFalse(view.pointerLocked)

        try checkCaptureRequirements(view, window)
        view.setPlaybackActive(false)
        try click(view)
        XCTAssertFalse(view.pointerLocked)
        view.setPlaybackActive(true)

        view.runtime.set("off", .bool(true))
        view.updateNow()
        try click(view)
        XCTAssertFalse(view.pointerLocked)
        XCTAssertEqual(locks, 0)
    }

    func testSystemShortcutsAndMenuClicksReleaseTheLock() throws {
        let (view, window) = try lockedDirectView()
        view.pointerLockMonitor(try key(0, "a", window: window))
        XCTAssertTrue(view.pointerLocked)
        view.pointerLockMonitor(try key(48, "\t", modifiers: .command, window: window))
        XCTAssertFalse(view.pointerLocked)

        try click(view)
        view.pointerLockMonitor(try mouse(.leftMouseDown, view, CGPoint(x: 150, y: 120)))
        XCTAssertTrue(view.pointerLocked)
        view.pointerLockMonitor(try mouse(.rightMouseDown, view, CGPoint(x: 150, y: 120)))
        XCTAssertFalse(view.pointerLocked)

        try click(view)
        view.pointerLockMonitor(try mouse(.leftMouseDown, view, CGPoint(x: 150, y: 120), modifiers: .control))
        XCTAssertFalse(view.pointerLocked)

        try click(view)
        view.rightMouseDown(with: try mouse(.rightMouseDown, view, CGPoint(x: 150, y: 120)))
        XCTAssertFalse(view.pointerLocked)
        XCTAssertEqual(unlocks, 4)
    }

    func testFocusAndWindowChangesReleaseTheLock() throws {
        let (view, window) = try lockedDirectView()
        window.makeFirstResponder(nil)
        XCTAssertFalse(view.pointerLocked)
        XCTAssertFalse(view.inputCaptureHintShown)

        try click(view)
        window.key = false
        NotificationCenter.default.post(name: NSWindow.didResignKeyNotification, object: window)
        XCTAssertFalse(view.pointerLocked)
        window.key = true

        window.acceptsMouseMovedEvents = true
        try click(view)
        NotificationCenter.default.post(name: NSWindow.didChangeOcclusionStateNotification, object: window)
        XCTAssertTrue(view.pointerLocked)
        window.shown = false
        NotificationCenter.default.post(name: NSWindow.didChangeOcclusionStateNotification, object: window)
        XCTAssertFalse(view.pointerLocked)
        window.shown = true

        try click(view)
        NotificationCenter.default.post(name: NSWindow.willBeginSheetNotification, object: window)
        XCTAssertFalse(view.pointerLocked)

        try click(view)
        NotificationCenter.default.post(name: NSWindow.didMiniaturizeNotification, object: window)
        XCTAssertFalse(view.pointerLocked)

        try click(view)
        NotificationCenter.default.post(name: NSApplication.willResignActiveNotification, object: NSApp)
        XCTAssertFalse(view.pointerLocked)

        try click(view)
        NotificationCenter.default.post(name: NSWindow.willCloseNotification, object: window)
        XCTAssertFalse(view.pointerLocked)
        XCTAssertTrue(window.acceptsMouseMovedEvents)
        XCTAssertEqual(locks, 7)
        XCTAssertEqual(unlocks, 7)
    }

    func testLeavingTheWindowHidingPausingOrLosingTheViewReleasesTheLock() throws {
        let (view, window) = try lockedDirectView()
        view.isHidden = true
        XCTAssertFalse(view.pointerLocked)
        view.isHidden = false

        try click(view)
        view.setPlaybackActive(false)
        XCTAssertFalse(view.pointerLocked)
        view.setPlaybackActive(true)

        try click(view)
        view.runtime.set("off", .bool(true))
        view.updateNow()
        XCTAssertFalse(view.routeCapturedPointer(try move(1, 1)))
        XCTAssertFalse(view.pointerLocked)
        view.runtime.set("off", .bool(false))
        view.updateNow()

        try click(view)
        _ = view.routeCapturedPointer(try move(4, 0))
        view.runtime.set("gone", .bool(true))
        view.updateNow()
        view.lockFlushPointerLook()
        XCTAssertFalse(view.pointerLocked)
        view.runtime.set("gone", .bool(false))
        view.updateNow()

        try click(view)
        LoomPlatformView.releaseActivePointerLock()
        XCTAssertFalse(view.pointerLocked)

        try click(view)
        window.contentView = nil
        XCTAssertFalse(view.pointerLocked)
        XCTAssertEqual(unlocks, 6)
    }

    func testUntrustedDirectPagePlaybackPauseStopsSourcesFramesAnimationsAndPointerLock() throws {
        let visible = LoomFrameClock.assumeVisible
        LoomFrameClock.assumeVisible = true
        defer { LoomFrameClock.assumeVisible = visible }
        var starts = 0
        var cancels = 0
        let libraries = LoomLibraries([LoomLibrary(name: "feed", summary: "", functions: [
            LoomFunction("tick", kind: .source, access: .public, summary: "")
        ])])
        libraries.implementSource("feed.tick") { _, _, publish in
            starts += 1
            publish(.int(starts))
            return { cancels += 1 }
        }
        let (view, _) = try makeDirectView("""
        import feed
        state n = 0 from feed.tick()
        state isLocked = false
        Rect().frame(width: 240, height: 160).fill("#333333").onLook { isLocked = locked }
        """, libraries: libraries, size: CGSize(width: 240, height: 160))
        let page: any LoomPageView = view
        var ticks = 0
        let stop = page.loomFrames(maxFps: 0) { _ in ticks += 1 }
        defer { stop() }
        for (step, active) in [true, false, true].enumerated() {
            if step > 0 { page.setPlaybackActive(active) }
            XCTAssertEqual(page.playbackActive, active)
            XCTAssertEqual(view.loomIsVisible, active)
            XCTAssertEqual(view.showsMotion, active)
            XCTAssertEqual(starts, step == 2 ? 2 : 1)
            XCTAssertEqual(cancels, step == 0 ? 0 : 1)
            XCTAssertEqual(view.session.activeSubscriptions, active ? 1 : 0)
            XCTAssertEqual(view.content.speed, active ? 1 : 0)
            XCTAssertEqual(view.renderer.dustFrozen, !active)
            if !active { XCTAssertFalse(page.pointerLocked) }
            try click(view, CGPoint(x: 120, y: 80))
            XCTAssertEqual(page.pointerLocked, active)
            if !active {
                let paused = ticks
                RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.05))
                XCTAssertEqual(ticks, paused)
            }
        }
    }

    func testOnlyOneViewHoldsTheLock() throws {
        let (first, _) = try lockedDirectView()
        let (second, _) = try lockedDirectView()
        XCTAssertFalse(first.pointerLocked)
        XCTAssertTrue(second.pointerLocked)
        XCTAssertEqual(unlocks, 1)
    }

    func testADroppedLockRestoresTheCursor() throws {
        let view = try openPage("state n = 0\nRect().onLook { n += 1 }", width: 10, height: 10, encoded: true)
        let window = makeWindow(frame: view.frame)
        defer { window.close() }
        let page = try XCTUnwrap(view.runtime.handle?.id)
        let started = try XCTUnwrap(LoomPointerLockBridge.begin(page: page, window: 0, at: .zero, time: 0, scale: 1, system: false, locked: true))
        var lock: LoomPointerLock? = LoomPointerLock(id: started.id, window: window, capture: LoomPlatformView.pointerCapture)
        XCTAssertNotNil(lock)
        XCTAssertEqual(locks, 1)
        XCTAssertTrue(LoomPointerLockBridge.isLocked(id: started.id, window: 0))
        lock = nil
        XCTAssertEqual(unlocks, 1)
        XCTAssertFalse(LoomPointerLockBridge.isLocked(id: started.id, window: 0))
    }

    func testGestureCaptureDependsOnAHandlerUnderThePointer() throws {
        let (view, _) = try makeDirectView()
        XCTAssertTrue(view.capturesGesture(.scroll, at: CGPoint(x: 150, y: 120)))
        XCTAssertFalse(view.capturesGesture(.magnify, at: CGPoint(x: 150, y: 120)))
        XCTAssertFalse(view.capturesGesture(.scroll, at: CGPoint(x: 150, y: 400)))
        let (swipe, _) = try makeDirectView("state n = 0\nRect().frame(width: 300, height: 200).onSwipe { n += direction }")
        XCTAssertTrue(swipe.capturesGesture(.scroll, at: CGPoint(x: 150, y: 120)))
        let (plain, _) = try makeDirectView("state n = 0\nRect().frame(width: 300, height: 200).onTap { n += 1 }")
        XCTAssertFalse(plain.capturesGesture(.scroll, at: CGPoint(x: 150, y: 120)))
        XCTAssertFalse(plain.capturesGesture(try gesture(3, phase: 1)))
    }

    func testDirectPageLocksOnClickAndCoalescesMovesOncePerFrame() throws {
        let (view, window) = try makeDirectView()
        window.acceptsMouseMovedEvents = false
        try click(view)
        XCTAssertTrue(view.pointerLocked)
        XCTAssertEqual(locks, 1)
        XCTAssertTrue(window.firstResponder === view)
        XCTAssertTrue(window.acceptsMouseMovedEvents)
        XCTAssertEqual(view.session.value(of: "isLocked"), .bool(true))
        XCTAssertEqual(view.session.value(of: "calls"), .int(1))
        XCTAssertEqual(view.session.value(of: "taps"), .int(0))
        XCTAssertTrue(view.inputCaptureHintShown)
        XCTAssertTrue(view.captureHintPill?.layer.superlayer === view.layer)
        XCTAssertGreaterThan(view.captureHintPill?.layer.zPosition ?? 0, view.content.zPosition)

        for _ in 0..<3 { XCTAssertTrue(view.routeCapturedPointer(try move(3, -2))) }
        XCTAssertTrue(view.routeCapturedPointer(try move(1, 1, .leftMouseDragged)))
        XCTAssertEqual(view.session.value(of: "calls"), .int(1))
        view.lockFlushPointerLook()
        XCTAssertEqual(view.session.value(of: "calls"), .int(2))
        XCTAssertEqual(number(view, "lookX"), 10, accuracy: 0.001)
        XCTAssertEqual(number(view, "lookY"), -5, accuracy: 0.001)
        view.lockFlushPointerLook()
        XCTAssertEqual(view.session.value(of: "calls"), .int(2))

        try click(view)
        XCTAssertEqual(view.session.value(of: "taps"), .int(1))
        XCTAssertTrue(view.pointerLocked)

        view.releasePointerLock()
        XCTAssertFalse(window.acceptsMouseMovedEvents)
        XCTAssertEqual(view.session.value(of: "isLocked"), .bool(false))
        XCTAssertFalse(view.routeCapturedPointer(try move(5, 5)))
    }

    func testDirectPageNeverLocksWithoutAUserPressAndHostHint() throws {
        let untrustedSource = """
        state lookX = 0.0
        state isLocked = false
        state taps = 0
        state off = false
        state hidden = false
        on poke() { lookX = lookX + 1 }
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 300, height: 200).fill("#333333")
                .onLook { lookX = lookX + dx; isLocked = locked }
                .onTap { taps += 1 }
                .disabled(off)
                .hidden(hidden)
                .id("scene")
            Button("Pause") { taps += 100 }.frame(width: 60, height: 24).id("pause")
        }
        """
        let (view, window) = try makeDirectView(untrustedSource)
        _ = view.session.handle("poke")
        view.updateNow()
        XCTAssertEqual(number(view, "lookX"), 1, accuracy: 0.001)
        XCTAssertFalse(view.pointerLocked)

        view.mouseMoved(with: try mouse(.mouseMoved, view, CGPoint(x: 150, y: 120)))
        view.rightMouseDown(with: try mouse(.rightMouseDown, view, CGPoint(x: 150, y: 120)))
        view.scrollWheel(with: try gesture(-4, phase: 1))
        view.keyDown(with: try key(0, "a", window: window))
        XCTAssertFalse(view.pointerLocked)

        try checkCaptureRequirements(view, window)

        view.session.set("off", .bool(true))
        view.updateNow()
        try click(view)
        XCTAssertFalse(view.pointerLocked)
        view.session.set("off", .bool(false))
        view.updateNow()

        let otherWindow = PointerLockWindow(frame: NSRect(x: 0, y: 0, width: 100, height: 100))
        windows.append(otherWindow)
        let foreignDown = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: CGPoint(x: 50, y: 50), modifierFlags: [], timestamp: 0, windowNumber: otherWindow.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        view.mouseDown(with: foreignDown)
        XCTAssertFalse(view.pointerLocked)

        view.session.set("hidden", .bool(true))
        view.updateNow()
        try click(view)
        XCTAssertFalse(view.pointerLocked)
        XCTAssertEqual(locks, 0)
    }

    func testDirectPageEscapeEndsPointerLockBeforeDocumentHearsTheKey() throws {
        let orderingSource = """
        state isLocked = false
        state keySawLocked = true
        state keys = ""
        on key(code) {
            keySawLocked = isLocked
            keys = keys + code + ","
        }
        Rect().frame(width: 300, height: 200).fill("#333333")
            .onLook { isLocked = locked }
        """
        let (view, window) = try lockedDirectView(orderingSource)
        XCTAssertEqual(view.session.value(of: "isLocked"), .bool(true))

        view.keyDown(with: try key(53, "\u{1b}", window: window))
        XCTAssertFalse(view.pointerLocked)
        XCTAssertEqual(unlocks, 1)
        XCTAssertEqual(view.session.value(of: "isLocked"), .bool(false))
        XCTAssertEqual(view.session.value(of: "keySawLocked"), .bool(false))
        XCTAssertEqual(view.session.value(of: "keys"), .string("escape,"))

        view.session.set("keySawLocked", .bool(true))
        view.updateNow()
        try click(view)
        XCTAssertTrue(view.pointerLocked)
        view.routeGameKey(try key(53, "\u{1b}", window: window), down: true)
        XCTAssertFalse(view.pointerLocked)
        XCTAssertEqual(view.session.value(of: "isLocked"), .bool(false))
        XCTAssertEqual(view.session.value(of: "keySawLocked"), .bool(false))
        XCTAssertEqual(view.session.value(of: "keys"), .string("escape,escape,"))

        try click(view)
        view.pointerLockMonitor(try key(53, "\u{1b}", window: window))
        XCTAssertFalse(view.pointerLocked)
        XCTAssertEqual(unlocks, 3)
    }

    func testDirectPageFocusWindowHideElementAndSingleOwnerReleaseLock() throws {
        let hiddenSource = """
        state isLocked = false
        state gone = false
        state off = false
        state hidden = false
        ZStack(alignment: .topLeading) {
            if !gone {
                Rect().frame(width: 300, height: 200).fill("#333333")
                    .onLook { isLocked = locked }
                    .disabled(off)
                    .hidden(hidden)
            }
        }
        """
        let (view, window) = try lockedDirectView(hiddenSource)

        for field in ["off", "hidden"] {
            view.session.set(field, .bool(true))
            view.updateNow()
            XCTAssertFalse(view.routeCapturedPointer(try move(1, 1)))
            XCTAssertFalse(view.pointerLocked)
            view.session.set(field, .bool(false))
            view.updateNow()
            try click(view)
            XCTAssertTrue(view.pointerLocked)
        }
        _ = view.routeCapturedPointer(try move(4, 0))
        view.session.set("gone", .bool(true))
        view.updateNow()
        view.lockFlushPointerLook()
        XCTAssertFalse(view.pointerLocked)
        view.session.set("gone", .bool(false))
        view.updateNow()

        try click(view)
        let (other, _) = try lockedDirectView()
        XCTAssertFalse(view.pointerLocked)
        XCTAssertTrue(other.pointerLocked)

        try click(view)
        XCTAssertTrue(view.pointerLocked)
        XCTAssertFalse(other.pointerLocked)

        LoomPlatformView.releaseActivePointerLock()
        XCTAssertFalse(view.pointerLocked)

        try click(view)
        window.contentView = nil
        XCTAssertFalse(view.pointerLocked)
    }

    func testDirectPageGesturesWhileLockedAndCaptureProbes() throws {
        let (view, _) = try lockedDirectView()
        XCTAssertTrue(view.capturesGesture(try gesture(-4, phase: 1)))
        XCTAssertTrue(view.routeCapturedPointer(try gesture(-4, phase: 1)))
        view.scrollWheel(with: try gesture(-6, phase: 2))
        XCTAssertNotEqual(number(view, "scrolled"), 0)
        view.releasePointerLock()
        XCTAssertFalse(view.routeCapturedPointer(try gesture(-4, phase: 1)))

        XCTAssertTrue(view.capturesGesture(.scroll, at: CGPoint(x: 150, y: 120)))
        XCTAssertFalse(view.capturesGesture(.magnify, at: CGPoint(x: 150, y: 120)))
        XCTAssertFalse(view.capturesGesture(.scroll, at: CGPoint(x: 150, y: 400)))
        let (swipe, _) = try makeDirectView("state n = 0\nRect().frame(width: 300, height: 200).onSwipe { n += direction }")
        XCTAssertTrue(swipe.capturesGesture(.scroll, at: CGPoint(x: 150, y: 120)))
        let (plain, _) = try makeDirectView("state n = 0\nRect().frame(width: 300, height: 200).onTap { n += 1 }")
        XCTAssertFalse(plain.capturesGesture(.scroll, at: CGPoint(x: 150, y: 120)))
        XCTAssertFalse(plain.capturesGesture(try gesture(3, phase: 1)))
    }
}
