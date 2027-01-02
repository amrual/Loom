import AppKit
import XCTest
import LoomApp
@testable import LoomCompiler
@_spi(LoomTools) @testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

private final class PlaybackPageEvents: PageEvents {
    func ready(_ page: Page) {}
    func action(_ page: Page, name: String, arguments: [LoomApp.Value]) {}
    func call(_ page: Page, request: Request, library: String, function: String, arguments: [LoomApp.Value]) {}
    func mediaNeeded(_ page: Page, ticket: Ticket, source: String, request: MediaRequest) {}
    func mediaReleased(_ page: Page, ticket: Ticket) {}
    func failed(_ page: Page, failure: PageFailure) {}
}

private final class PlaybackWindow: NSWindow {
    private static var nextNumber = 30_000
    private let fallbackNumber: Int = {
        nextNumber += 1
        return nextNumber
    }()
    var key = true
    override var windowNumber: Int { let n = super.windowNumber; return n > 0 ? n : fallbackNumber }
    override var isKeyWindow: Bool { key }
    override var occlusionState: NSWindow.OcclusionState { [.visible] }
}

final class DirectPagePlaybackTests: LoomUITestCase {
    private var pages: [Page] = []
    private var savedCapture = LoomPlatformView.pointerCapture
    private var savedActive = LoomPlatformView.appIsActive
    private var savedEventWindow = LoomPlatformView.eventWindow
    private var savedAssumeVisible = LoomFrameClock.assumeVisible

    override func setUp() {
        super.setUp()
        _ = NSApplication.shared
        savedCapture = LoomPlatformView.pointerCapture
        savedActive = LoomPlatformView.appIsActive
        savedEventWindow = LoomPlatformView.eventWindow
        savedAssumeVisible = LoomFrameClock.assumeVisible
        LoomPlatformView.pointerCapture = LoomPointerCapture(lock: {}, unlock: {})
        LoomPlatformView.appIsActive = { true }
        LoomFrameClock.assumeVisible = true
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
        LoomFrameClock.assumeVisible = savedAssumeVisible
        super.tearDown()
    }

    func testUntrustedDirectPagePlaybackPauseStopsSourcesFramesAnimationsAndPointerLock() throws {
        var subscriptions = 0
        var cancels = 0
        var lib = LoomLibraries([LoomLibrary(name: "feed", summary: "", functions: [
            LoomFunction("tick", kind: .source, access: .public, summary: "")
        ])])
        lib.implementSource("feed.tick") { _, _, publish in
            subscriptions += 1
            publish(.int(subscriptions))
            return { cancels += 1 }
        }
        let source = """
        import feed
        state n = 0 from feed.tick()
        state isLocked = false
        Rect().frame(width: 240, height: 160).fill("#333333")
            .onLook { isLocked = locked }
        """
        let doc = try Document(data: LoomCompiler.compile(source, libraries: lib, trust: .untrusted).encoded())
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = lib
        var built: LoomMacPageView?
        let events = PlaybackPageEvents()
        let destination = Destination { page, _, values, _ in
            let view = LoomMacPageView(page: page, document: doc, context: context, values: values, frame: NSRect(x: 0, y: 0, width: 240, height: 160), images: nil, trust: .untrusted)
            try page.attach(view.session) { _ in }
            built = view
        }
        let page = try Page("playback-direct", destination, [:], .init(), events)
        pages.append(page)
        let direct = try XCTUnwrap(built)
        let pageView: any LoomPageView = direct
        direct.inputCaptureHint = "Press Esc to exit"
        let window = PlaybackWindow(direct)
        windows.append(window)
        direct.session.activateSources()
        direct.updateNow()

        XCTAssertTrue(pageView.playbackActive)
        XCTAssertTrue(direct.loomIsVisible)
        XCTAssertEqual(subscriptions, 1)
        XCTAssertEqual(cancels, 0)
        XCTAssertEqual(direct.session.activeSubscriptions, 1)

        var frameTicks = 0
        let stop = pageView.loomFrames(maxFps: 0) { _ in frameTicks += 1 }
        defer { stop() }
        XCTAssertTrue(direct.showsMotion)

        let p = CGPoint(x: 120, y: 80)
        direct.mouseDown(with: LoomUITests.event(direct, .leftMouseDown, p, at: 0))
        direct.mouseUp(with: LoomUITests.event(direct, .leftMouseUp, p, at: 0))
        XCTAssertTrue(pageView.pointerLocked)

        pageView.setPlaybackActive(false)
        XCTAssertFalse(pageView.playbackActive)
        XCTAssertFalse(pageView.pointerLocked)
        XCTAssertFalse(direct.loomIsVisible)
        XCTAssertFalse(direct.showsMotion)
        XCTAssertEqual(cancels, 1)
        XCTAssertEqual(direct.session.activeSubscriptions, 0)
        XCTAssertEqual(direct.content.speed, 0)
        XCTAssertTrue(direct.renderer.dustFrozen)

        direct.mouseDown(with: LoomUITests.event(direct, .leftMouseDown, p, at: 0))
        direct.mouseUp(with: LoomUITests.event(direct, .leftMouseUp, p, at: 0))
        XCTAssertFalse(pageView.pointerLocked)

        let ticksWhilePaused = frameTicks
        RunLoop.current.run(until: Date(timeIntervalSinceNow: 0.05))
        XCTAssertEqual(frameTicks, ticksWhilePaused)

        pageView.setPlaybackActive(true)
        XCTAssertTrue(pageView.playbackActive)
        XCTAssertTrue(direct.loomIsVisible)
        XCTAssertTrue(direct.showsMotion)
        XCTAssertEqual(subscriptions, 2)
        XCTAssertEqual(direct.session.activeSubscriptions, 1)
        XCTAssertEqual(direct.content.speed, 1)
        XCTAssertFalse(direct.renderer.dustFrozen)

        direct.mouseDown(with: LoomUITests.event(direct, .leftMouseDown, p, at: 0))
        direct.mouseUp(with: LoomUITests.event(direct, .leftMouseUp, p, at: 0))
        XCTAssertTrue(pageView.pointerLocked)
    }
}
