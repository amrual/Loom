import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class ShownWindow: NSWindow {
    var key = true
    override var isVisible: Bool { true }
    override var isKeyWindow: Bool { key }
    override var occlusionState: NSWindow.OcclusionState { .visible }
}

private final class FilmControl: LoomNativePlaybackControl {
    let view = NSView()
    var playable: [Bool] = []
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
    func setPlayable(_ playable: Bool) { self.playable.append(playable) }
}

private final class FilmLayer: LoomHostedLayer {
    let layer = CALayer()
    var playable: [Bool] = []
    var playsMedia: Bool { true }
    func update(_ element: LoomMediaSlot, size: CGSize, scale: CGFloat, space: CGColorSpace, theme: LoomTheme) {}
    func setPlayable(_ playable: Bool) { self.playable.append(playable) }
}

final class WindowReturnTests: XCTestCase {
    private func window(_ view: NSView) -> NSWindow {
        let window = ShownWindow(contentRect: NSRect(x: 80, y: 80, width: 200, height: 100), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        window.contentView = NSView(frame: view.frame)
        window.contentView?.addSubview(view)
        addTeardownBlock { window.close() }
        return window
    }

    private func timed() throws -> LoomMacPageView {
        let view = try openPage("""
        state fired = false
        state ticks = 0
        on run { after(0.2) { fired = true } every(0.04) { ticks += 1 } }
        Text(fired ? "yes" : "no")
        """, width: 200, height: 100, trust: .app)
        return view
    }

    private func spin(_ seconds: Double) { RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds)) }

    func testTimersSurviveAReturnInTheSameTurn() throws {
        let view = try timed(), window = window(view), host = try XCTUnwrap(window.contentView)
        XCTAssertTrue(view.runtime.handle("run", []))
        spin(0.05)
        view.removeFromSuperview()
        XCTAssertNil(view.window)
        host.addSubview(view)
        let ticks = view.runtime.value(of: "ticks")?.asInt ?? 0
        spin(0.3)
        XCTAssertEqual(view.runtime.value(of: "fired"), .bool(true))
        XCTAssertGreaterThan(view.runtime.value(of: "ticks")?.asInt ?? 0, ticks)
    }

    func testTimersEndWhenTheViewStaysOutOfAWindow() throws {
        let view = try timed(), window = window(view), host = try XCTUnwrap(window.contentView)
        XCTAssertTrue(view.runtime.handle("run", []))
        spin(0.05)
        view.removeFromSuperview()
        spin(0.02)
        let ticks = view.runtime.value(of: "ticks")
        host.addSubview(view)
        spin(0.3)
        XCTAssertEqual(view.runtime.value(of: "fired"), .bool(false), "a later return does not bring the timers back")
        XCTAssertEqual(view.runtime.value(of: "ticks"), ticks)
        XCTAssertTrue(view.runtime.handle("run", []))
        spin(0.3)
        XCTAssertEqual(view.runtime.value(of: "fired"), .bool(true), "new timers run after the return")
    }

    private func kept(frameTimers: Bool = false) throws -> LoomMacPageView {
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.usesFrameTimers = frameTimers
        return openPage(document: try LoomCompiler.compile("""
        meta keepsTimers = true
        state fired = false
        state ticks = 0
        on run { after(0.2) { fired = true } every(0.04) { ticks += 1 } }
        Text(fired ? "yes" : "no")
        """), context: context, frame: NSRect(x: 0, y: 0, width: 200, height: 100), trust: .app)
    }

    func testKeptTimersRunWhileTheViewHasNoWindowAndAfterItsWindowCloses() throws {
        for frameTimers in [false, true] {
            let view = try kept(frameTimers: frameTimers), window = window(view)
            XCTAssertTrue(view.runtime.handle("run", []))
            spin(0.05)
            view.removeFromSuperview()
            spin(0.1)
            let ticks = view.runtime.value(of: "ticks")?.asInt ?? 0
            spin(0.3)
            XCTAssertEqual(view.runtime.value(of: "fired"), .bool(true), "frame timers \(frameTimers)")
            XCTAssertGreaterThan(view.runtime.value(of: "ticks")?.asInt ?? 0, ticks + 2, "frame timers \(frameTimers)")
            window.contentView?.addSubview(view)
            spin(0.05)
            window.close()
            let afterClose = view.runtime.value(of: "ticks")?.asInt ?? 0
            spin(0.2)
            XCTAssertGreaterThan(view.runtime.value(of: "ticks")?.asInt ?? 0, afterClose, "frame timers \(frameTimers)")
        }
    }

    func testKeptTimersStopWhenTheViewIsReleased() throws {
        weak var released: LoomMacPageView?
        var probe: LoomRustSession?
        try autoreleasepool {
            let view = try kept()
            released = view
            probe = view.runtime
            XCTAssertTrue(view.runtime.handle("run", []))
        }
        XCTAssertNil(released)
        spin(0.3)
        XCTAssertEqual(probe?.value(of: "fired"), .bool(false))
    }

    func testAnUntrustedDocumentCannotKeepTimers() throws {
        let view = try openPage("meta keepsTimers = true\nText(\"x\")", width: 200, height: 100, trust: .untrusted)
        XCTAssertFalse(view.runtime.keepsTimers)
        XCTAssertTrue(try kept().runtime.keepsTimers)
    }

    func testAnAnimatedShaderPaintedWithoutAWindowRunsOnceItGetsOne() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let holder = NSView(frame: NSRect(x: 0, y: 0, width: 200, height: 100)), shown = window(holder)
        XCTAssertTrue(shown.isVisible)
        let view = openPage(document: try LoomCompiler.compile("Text(\"x\").shader(\"shimmer\", animated: true).id(\"v\")"), frame: holder.bounds, trust: .app)
        view.updateNow()
        let shader = try XCTUnwrap(view.mountedLayer("v")?.shader)
        XCTAssertFalse(LoomShaderTicker.shared.isRunning)
        let draws = shader.draws
        holder.addSubview(view)
        XCTAssertTrue(LoomShaderTicker.shared.isRunning)
        spin(0.3)
        XCTAssertGreaterThan(shader.draws, draws + 1)
        view.removeFromSuperview()
        spin(0.1)
        XCTAssertFalse(LoomShaderTicker.shared.isRunning)
    }

    func testUntrustedDirectPageStopsSourcesAndFrameTimersWhenPausedHiddenOrClosed() throws {
        var starts = 0, cancels = 0
        var libraries = LoomLibraries([LoomLibrary(name: "src", summary: "", functions: [
            LoomFunction("live", kind: .source, access: .public, summary: "")
        ])])
        libraries.implementSource("src.live") { _, _, publish in
            starts += 1
            publish(.int(starts))
            return { cancels += 1 }
        }
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = libraries
        context.usesFrameTimers = true
        let document = try LoomCompiler.compile("""
        import src
        state n = 0 from src.live()
        state ticks = 0
        on run() { every(0.1) { ticks += 1 } }
        Text(str(n + ticks))
        """, libraries: libraries, trust: .untrusted)
        let rate = LoomFrameClock.benchRate
        LoomFrameClock.benchRate = 60
        defer { LoomFrameClock.benchRate = rate }
        let view = openPage(document: document, context: context, frame: NSRect(x: 0, y: 0, width: 200, height: 100), trust: .untrusted, startsSources: false)
        let hostWindow = window(view)
        view.setPlaybackActive(false)
        XCTAssertTrue(view.runtime.handle("run", []))
        spin(0.25)
        XCTAssertEqual(starts, 0)
        XCTAssertEqual(view.runtime.value(of: "ticks"), .int(0) as Value?)
        view.setPlaybackActive(true)
        let startDeadline = Date().addingTimeInterval(2)
        while (view.runtime.value(of: "ticks")?.asInt ?? 0) == 0, Date() < startDeadline { spin(0.02) }
        XCTAssertEqual(starts, 1)
        let running = view.runtime.value(of: "ticks")?.asInt ?? 0
        XCTAssertGreaterThan(running, 0)
        view.setPlaybackActive(false)
        XCTAssertEqual(cancels, 1)
        let paused = view.runtime.value(of: "ticks")?.asInt ?? 0
        spin(0.25)
        XCTAssertEqual(view.runtime.value(of: "ticks")?.asInt ?? -1, paused)
        view.setPlaybackActive(true)
        XCTAssertEqual(starts, 2)
        let resumeDeadline = Date().addingTimeInterval(2)
        while (view.runtime.value(of: "ticks")?.asInt ?? 0) == paused, Date() < resumeDeadline { spin(0.02) }
        XCTAssertGreaterThan(view.runtime.value(of: "ticks")?.asInt ?? 0, paused)
        view.isHidden = true
        let hidden = view.runtime.value(of: "ticks")?.asInt ?? 0
        spin(0.25)
        XCTAssertEqual(view.runtime.value(of: "ticks")?.asInt ?? -1, hidden)
        view.isHidden = false
        let unhideDeadline = Date().addingTimeInterval(2)
        while (view.runtime.value(of: "ticks")?.asInt ?? 0) == hidden, Date() < unhideDeadline { spin(0.02) }
        XCTAssertGreaterThan(view.runtime.value(of: "ticks")?.asInt ?? 0, hidden)
        hostWindow.close()
        let closed = view.runtime.value(of: "ticks")?.asInt ?? 0
        spin(0.25)
        XCTAssertEqual(view.runtime.value(of: "ticks")?.asInt ?? -1, closed)
    }

    func testUntrustedDirectPageStopsFilmsWhenPausedHiddenOrClosed() throws {
        let document = try LoomCompiler.compile("""
        VStack(spacing: 0) {
            Media("film:native").frame(width: 80, height: 40)
            Media("layer:clip").frame(width: 80, height: 40)
        }.frame(width: 200, height: 100)
        """, trust: .untrusted)
        let native = FilmControl(), layer = FilmLayer()
        let view = openPage(document: document, frame: NSRect(x: 0, y: 0, width: 200, height: 100), media: { _, _ in native }, layers: { $0.image.hasPrefix("layer:") ? layer : nil }, trust: .untrusted, rendersInitially: false)
        let hostWindow = window(view)
        view.updateNow()
        XCTAssertEqual(native.playable.last, true)
        XCTAssertEqual(layer.playable.last, true)
        view.setPlaybackActive(false)
        XCTAssertEqual(native.playable.last, false)
        XCTAssertEqual(layer.playable.last, false)
        view.setPlaybackActive(true)
        XCTAssertEqual(native.playable.last, true)
        XCTAssertEqual(layer.playable.last, true)
        view.isHidden = true
        XCTAssertEqual(native.playable.last, false)
        XCTAssertEqual(layer.playable.last, false)
        view.isHidden = false
        XCTAssertEqual(native.playable.last, true)
        XCTAssertEqual(layer.playable.last, true)
        hostWindow.close()
        XCTAssertEqual(native.playable.last, false)
        XCTAssertEqual(layer.playable.last, false)
        let second = window(view)
        view.updateNow()
        XCTAssertEqual(native.playable.last, true)
        XCTAssertEqual(layer.playable.last, true)
        view.page?.close()
        XCTAssertEqual(native.playable.last, false)
        XCTAssertEqual(layer.playable.last, false)
        withExtendedLifetime(second) {}
    }

    func testUntrustedDirectPageStopsGamesWhenPausedHiddenOrClosed() throws {
        let document = try LoomCompiler.compile("""
        import g3d
        state ticks = 0
        on tick(dt) { ticks += 1 }
        Scene3D(shadows: false) { Mesh(.sphere).body3d(.custom, mass: 1).id("ball") }.frame(width: 200, height: 100)
        """, trust: .untrusted)
        let rate = LoomFrameClock.benchRate
        LoomFrameClock.benchRate = 60
        defer { LoomFrameClock.benchRate = rate }
        let view = openPage(document: document, frame: NSRect(x: 0, y: 0, width: 200, height: 100), trust: .untrusted, rendersInitially: false)
        let hostWindow = window(view)
        view.updateNow()
        let deadline = Date().addingTimeInterval(3)
        while (view.runtime.value(of: "ticks")?.asInt ?? 0) == 0, Date() < deadline { spin(0.02); view.updateNow() }
        let active = view.runtime.value(of: "ticks")?.asInt ?? 0
        XCTAssertGreaterThan(active, 0)
        view.setPlaybackActive(false)
        let paused = view.runtime.value(of: "ticks")?.asInt ?? 0
        spin(0.15)
        XCTAssertEqual(view.runtime.value(of: "ticks")?.asInt ?? -1, paused)
        view.setPlaybackActive(true)
        let resume = Date().addingTimeInterval(3)
        while (view.runtime.value(of: "ticks")?.asInt ?? 0) == paused, Date() < resume { spin(0.02); view.updateNow() }
        XCTAssertGreaterThan(view.runtime.value(of: "ticks")?.asInt ?? 0, paused)
        view.isHidden = true
        let hidden = view.runtime.value(of: "ticks")?.asInt ?? 0
        spin(0.15)
        XCTAssertEqual(view.runtime.value(of: "ticks")?.asInt ?? -1, hidden)
        view.isHidden = false
        let unhide = Date().addingTimeInterval(3)
        while (view.runtime.value(of: "ticks")?.asInt ?? 0) == hidden, Date() < unhide { spin(0.02); view.updateNow() }
        XCTAssertGreaterThan(view.runtime.value(of: "ticks")?.asInt ?? 0, hidden)
        hostWindow.close()
        let closed = view.runtime.value(of: "ticks")?.asInt ?? 0
        spin(0.15)
        XCTAssertEqual(view.runtime.value(of: "ticks")?.asInt ?? -1, closed)
        let second = window(view)
        let reopened = Date().addingTimeInterval(3)
        while (view.runtime.value(of: "ticks")?.asInt ?? 0) == closed, Date() < reopened { spin(0.02); view.updateNow() }
        XCTAssertGreaterThan(view.runtime.value(of: "ticks")?.asInt ?? 0, closed)
        view.page?.close()
        XCTAssertFalse(view.loomIsVisible)
        spin(0.15)
        XCTAssertEqual(view.runtime.value(of: "ticks"), .null as Value?)
        withExtendedLifetime(second) {}
    }
}
