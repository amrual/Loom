import AppKit
@testable import LoomCoreAnimationCA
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

final class WindowTransitionTests: VisibleWindowTestCase {
    static func fixture() throws -> Document {
        try LoomCompiler.compile(fixture("window-transition"))
    }

    struct Setup {
        let overlay: CGRect
        let source: CGRect
        let frame: CGRect
        let content: CGRect
        let opening: Bool

        func local(_ rect: CGRect) -> CGRect {
            CGRect(x: rect.minX - overlay.minX, y: overlay.maxY - rect.maxY, width: rect.width, height: rect.height)
        }

        var state: [String: Value] {
            func list(_ r: CGRect) -> Value { .list([.double(Double(r.minX)), .double(Double(r.minY)), .double(Double(r.width)), .double(Double(r.height))]) }
            return ["opening": .bool(opening), "source": list(local(source)), "frame": list(local(frame)), "content": list(local(content)), "cornerRadius": .double(10), "snapshot": .bool(true)]
        }
    }

    func testAnOverlayTakesKeyOnlyWhenAsked() throws {
        let frame = CGRect(x: 0, y: 0, width: 200, height: 200)
        XCTAssertNil(LoomOverlayWindow(document: try Self.fixture(), screenFrame: frame, trust: .user))
        let quiet = try XCTUnwrap(LoomOverlayWindow(document: try Self.fixture(), screenFrame: frame, trust: .app))
        let opening = try XCTUnwrap(LoomOverlayWindow(document: try Self.fixture(), screenFrame: frame, trust: .app))
        windows += [quiet.window, opening.window]
        quiet.show(above: nil)
        opening.show(above: nil, takesKey: true)
        XCTAssertFalse(quiet.window.canBecomeKey)
        XCTAssertTrue(opening.window.canBecomeKey)
    }

    static let screen = CGRect(x: 0, y: 0, width: 1440, height: 900)

    static func setup(opening: Bool, titlebar: CGFloat = 0) -> Setup {
        let source = CGRect(x: 120, y: 640, width: 36, height: 36)
        let frame = CGRect(x: 520, y: 140, width: 400, height: 600)
        let content = CGRect(x: frame.minX, y: frame.minY, width: frame.width, height: frame.height - titlebar)
        let overlay = LoomOverlayWindow.screenFrame(spanning: [source, frame], margin: 100, screens: [screen])!
        return Setup(overlay: overlay, source: source, frame: frame, content: content, opening: opening)
    }

    func testTheOverlayFrameNeedsOneScreenHoldingBothCentres() {
        let screens = [CGRect(x: 0, y: 0, width: 1440, height: 900), CGRect(x: 1440, y: 0, width: 1920, height: 1080)]
        XCTAssertEqual(LoomOverlayWindow.screenFrame(spanning: [CGRect(x: 120, y: 640, width: 36, height: 36), CGRect(x: 520, y: 140, width: 400, height: 600)], margin: 100, screens: screens),
                       CGRect(x: 20, y: 40, width: 1000, height: 800))
        XCTAssertEqual(LoomOverlayWindow.screenFrame(spanning: [CGRect(x: 1300, y: 800, width: 100, height: 80)], margin: 100, screens: screens), CGRect(x: 1200, y: 700, width: 240, height: 200))
        XCTAssertNil(LoomOverlayWindow.screenFrame(spanning: [CGRect(x: 120, y: 640, width: 36, height: 36), CGRect(x: 1600, y: 100, width: 400, height: 600)], margin: 100, screens: screens))
    }

    private func track(_ id: String, in view: LoomMacPageView) throws -> LoomKeyframes {
        var reply = try XCTUnwrap(view.session.handle?.observe([.string("keyframes"), .string(id)]))
        return try XCTUnwrap(LoomKeyframes.parse(try XCTUnwrap(reply.value())), id)
    }

    #if DEBUG || LOOM_TEST_CLOCK
    @MainActor func testTheLiveContentAndTheBubbleFollowTheSampledCurveBetweenSamples() throws {
        try sampleLiveContent(opening: true)
        try sampleLiveContent(opening: false)
    }

    @MainActor func sampleLiveContent(opening: Bool) throws {
        let setup = Self.setup(opening: opening, titlebar: 28)
        let view = openPage(document: try Self.fixture(), initialState: setup.state, frame: CGRect(origin: .zero, size: setup.overlay.size), trust: .user, rendersInitially: false)
        let window = keepWindow(view, frame: CGRect(origin: .zero, size: setup.overlay.size))
        let clock = view.frameClock
        clock.useManualTime(period: 1.0 / 240)
        view.updateNow()
        let contentRect = try XCTUnwrap(view.pageRect(id: "content", layoutOnly: true))
        let live = layerBackedView()
        live.frame = contentRect
        view.addSubview(live)
        window.displayIfNeeded()
        CATransaction.flush()
        XCTAssertTrue(view.playKeyframes(of: "content", onto: live, holdsLastFrame: true))
        CATransaction.flush()
        let liveLayer = try XCTUnwrap(live.layer)
        let upward = liveLayer.convert(CGPoint(x: 0, y: 1), to: liveLayer.superlayer).y < liveLayer.convert(CGPoint.zero, to: liveLayer.superlayer).y
        let bubble = view.attachmentLayers(id: "bubble").flatMap { [$0] + ($0.sublayers ?? []) }
        let bubbleLayer = try XCTUnwrap(bubble.flatMap { [$0] + ($0.sublayers ?? []) }.first { $0.backgroundColor != nil })
        let shadowLayer = try XCTUnwrap(view.attachmentLayers(id: "shadow").flatMap { [$0] + ($0.sublayers ?? []) }.first { $0.shadowPath != nil })
        let root = try XCTUnwrap(view.layer)
        let bubbleKeys = try track("bubble", in: view)
        let contentKeys = try track("content", in: view)
        let shadowKeys = try track("shadow", in: view)
        let count = try XCTUnwrap(bubbleKeys.values["width"]?.count)
        XCTAssertGreaterThan(count, 40)
        let base = try XCTUnwrap(view.pageRect(id: "bubble", layoutOnly: true))
        func expected(_ time: Double, _ keys: LoomKeyframes, _ rect: CGRect) throws -> CGRect {
            let position = min(Double(count - 1), time / bubbleKeys.duration * Double(count - 1))
            let i = min(count - 2, Int(position))
            func sample(_ name: String) throws -> CGFloat {
                let values = try XCTUnwrap(keys.values[name])
                return CGFloat(values[i] + (values[i + 1] - values[i]) * (position - Double(i)))
            }
            let scale = try keys.values["scale"] == nil ? 1 : sample("scale")
            let width = try keys.values["width"] == nil ? rect.width * scale : sample("width")
            let height = try keys.values["height"] == nil ? rect.height * scale : sample("height")
            return try CGRect(x: rect.midX + sample("x") - width / 2, y: rect.midY + sample("y") - height / 2, width: width, height: height)
        }
        var checked = 0
        while (clock.frameTarget - 1) < bubbleKeys.duration - 1e-9 {
            let time = (clock.frameTarget - 1)
            if root.presentation() == nil { _ = try coreAnimationImage(of: root) }
            let rootPresentation = root.presentation() ?? root
            let bubble = try XCTUnwrap(bubbleLayer.presentation())
            let bubbleFrame = bubble.convert(bubble.bounds, to: rootPresentation)
            let want = try expected(time, bubbleKeys, base)
            for (a, b) in [(bubbleFrame.minX, want.minX), (bubbleFrame.minY, want.minY), (bubbleFrame.width, want.width), (bubbleFrame.height, want.height)] { XCTAssertEqual(a, b, accuracy: 0.2, "bubble at \(time)") }
            let shadow = try XCTUnwrap(shadowLayer.presentation())
            let shadowPath = try XCTUnwrap(shadow.shadowPath).boundingBox
            XCTAssertEqual(shadowPath.width, bubbleFrame.width, accuracy: 0.2, "shadow path at \(time)")
            XCTAssertEqual(shadowPath.height, bubbleFrame.height, accuracy: 0.2)
            let contentLayer = try XCTUnwrap(live.layer?.presentation())
            let contentFrame = contentLayer.frame
            let wantContent = try expected(time, contentKeys, contentRect)
            for (a, b) in [(contentFrame.minX, wantContent.minX), (contentFrame.minY, wantContent.minY), (contentFrame.width, wantContent.width), (contentFrame.height, wantContent.height)] { XCTAssertEqual(a, b, accuracy: 0.2, "content at \(time)") }
            XCTAssertEqual(CGFloat(contentLayer.opacity), CGFloat(bubble.opacity), accuracy: 0.002)
            let mask = try XCTUnwrap(live.layer?.mask?.presentation())
            let scale = contentFrame.width / contentRect.width
            let maskFrame = mask.frame
            let maskTop = upward ? contentRect.height - maskFrame.maxY : maskFrame.minY
            let maskVisible = CGRect(x: contentFrame.minX + maskFrame.minX * scale, y: contentFrame.minY + maskTop * scale, width: maskFrame.width * scale, height: maskFrame.height * scale)
            for (a, b) in [(maskVisible.minX, want.minX), (maskVisible.minY, want.minY), (maskVisible.width, want.width), (maskVisible.height, want.height)] { XCTAssertEqual(a, b, accuracy: 0.2, "mask at \(time)") }
            XCTAssertEqual(mask.cornerRadius * scale, bubble.cornerRadius, accuracy: 0.5)
            checked += 1
            clock.advanceManual(to: clock.frameTarget + clock.framePeriod)
        }
        XCTAssertGreaterThanOrEqual(checked, 2 * (count - 2))
        for _ in 0..<3 { clock.advanceManual(to: clock.frameTarget + clock.framePeriod) }
        let held = try XCTUnwrap(live.layer?.presentation())
        let end = try expected(bubbleKeys.duration, contentKeys, contentRect)
        for (a, b) in [(held.frame.minX, end.minX), (held.frame.minY, end.minY), (held.frame.width, end.width), (held.frame.height, end.height)] { XCTAssertEqual(a, b, accuracy: 0.2, "held content") }
        XCTAssertEqual(CGFloat(held.opacity), CGFloat(try XCTUnwrap(bubbleKeys.values["opacity"]?.last)), accuracy: 0.002)
        let shadowEnd = try XCTUnwrap(shadowLayer.presentation())
        XCTAssertEqual(CGFloat(shadowEnd.shadowOpacity), CGFloat(try XCTUnwrap(shadowKeys.values["shadowOpacity"]?.last)), accuracy: 0.002)
        XCTAssertEqual(shadowLayer.backgroundColor?.alpha ?? 0, 0)
        XCTAssertEqual(shadowLayer.shadowOffset, CGSize(width: 0, height: 18))
        if #available(macOS 10.15, *) { XCTAssertEqual(live.layer?.mask?.cornerCurve, .continuous) }
        live.removeKeyframes()
        XCTAssertNil(live.layer?.mask)
        XCTAssertNil(live.layer?.animation(forKey: "loom.mirror.transform"))
    }
    #endif

    func testTheSourceControlInAnotherWindowIsDrivenAndRestored() throws {
        let setup = Self.setup(opening: true)
        let overlay = try XCTUnwrap(LoomOverlayWindow(document: try Self.fixture(), screenFrame: setup.overlay, initialState: setup.state, trust: .app))
        windows.append(overlay.window)
        let other = keepWindow(frame: NSRect(x: 0, y: 0, width: 200, height: 200))
        let root = layerBackedView()
        root.frame = NSRect(x: 0, y: 0, width: 200, height: 200)
        other.contentView = root
        let button = layerBackedView()
        button.frame = NSRect(x: 20, y: 30, width: 40, height: 20)
        button.layer?.opacity = 0.8
        root.addSubview(button)
        overlay.view.updateNow()
        overlay.mirror("sourceControl", onto: button)
        let layer = try XCTUnwrap(button.layer)
        let transform = try XCTUnwrap(layer.animation(forKey: "loom.mirror.transform") as? CAKeyframeAnimation)
        let opacity = try XCTUnwrap(layer.animation(forKey: "loom.mirror.opacity") as? CAKeyframeAnimation)
        let source = try track("sourceControl", in: XCTUnwrap(overlay.view as? LoomMacPageView))
        XCTAssertEqual(transform.values?.count, source.values["scale"]?.count)
        XCTAssertEqual(transform.duration, source.duration, accuracy: 1e-9)
        let first = try XCTUnwrap(transform.values?.first as? NSValue).caTransform3DValue
        let centre = CGPoint(x: 20, y: 10)
        let mapped = CGPoint(x: first.m11 * 0 + first.m41, y: first.m22 * 0 + first.m42)
        XCTAssertEqual(first.m11, 0.6, accuracy: 1e-9)
        XCTAssertEqual(mapped.x, centre.x * 0.4, accuracy: 1e-9)
        XCTAssertEqual(mapped.y, centre.y * 0.4, accuracy: 1e-9)
        let opacities = try XCTUnwrap(opacity.values as? [NSNumber]).map { $0.doubleValue }
        XCTAssertEqual(opacities.first ?? -1, 0, accuracy: 1e-9)
        for (a, b) in zip(opacities, try XCTUnwrap(source.values["opacity"])) { XCTAssertEqual(a, Double(b) * 0.8, accuracy: 0.002) }
        XCTAssertEqual(layer.opacity, 0.8)
        overlay.finish()
        XCTAssertNotNil(layer.animation(forKey: "loom.mirror.transform"))
        XCTAssertFalse(overlay.window.isVisible)
        overlay.mirror("sourceControl", onto: button)
        overlay.close()
        XCTAssertNil(layer.animation(forKey: "loom.mirror.transform"))
        XCTAssertNil(layer.animation(forKey: "loom.mirror.opacity"))
        XCTAssertTrue(CATransform3DIsIdentity(layer.transform))
    }

    func testTheBorrowedContentFollowsTheDocumentAndReturnsToItsWindow() throws {
        let setup = Self.setup(opening: true)
        let overlay = try XCTUnwrap(LoomOverlayWindow(document: try Self.fixture(), screenFrame: setup.overlay, initialState: setup.state, trust: .app))
        windows.append(overlay.window)
        let callWindow = keepWindow(frame: setup.frame)
        let content = layerBackedView()
        content.frame = NSRect(origin: .zero, size: setup.frame.size)
        XCTAssertFalse(overlay.window.canBecomeKey)
        overlay.borrow(content, into: "content")
        XCTAssertTrue(content.superview === overlay.view)
        XCTAssertFalse(content.layer?.animation(forKey: "loom.mirror.transform")?.isRemovedOnCompletion ?? true)
        XCTAssertEqual(content.frame, setup.local(setup.content))
        XCTAssertNotNil(content.layer?.animation(forKey: "loom.mirror.transform"))
        XCTAssertEqual(content.layer?.mask?.name, "loom.mirror.mask")
        overlay.release(content)
        callWindow.contentView = content
        XCTAssertTrue(callWindow.contentView === content)
        XCTAssertNil(content.layer?.mask)
        XCTAssertNil(content.layer?.animation(forKey: "loom.mirror.transform"))
        overlay.close()
        XCTAssertTrue(callWindow.contentView === content)

        let closing = try XCTUnwrap(LoomOverlayWindow(document: try Self.fixture(), screenFrame: setup.overlay, initialState: Self.setup(opening: false).state, trust: .app))
        windows.append(closing.window)
        closing.borrow(content, into: "content")
        XCTAssertTrue(content.superview === closing.view)
        XCTAssertFalse(callWindow.contentView === content)
        closing.release(content)
        XCTAssertNil(content.superview)
        closing.close()
        XCTAssertNil(content.superview)
    }

    private func mirrorPage(_ tracks: String) throws -> LoomMacPageView {
        let view = try shown(openPage(#"Rect().frame(width: 20, height: 20).keyframes(\#(tracks)).id("a")"#, width: 40, height: 40))
        view.window?.orderFront(nil)
        return view
    }

    func testTheMirrorReportsTheEndOfItsRun() throws {
        let view = try mirrorPage(#"opacity: [0, 1], duration: 0.05"#)
        let target = layerBackedView()
        target.frame = NSRect(x: 0, y: 0, width: 20, height: 20)
        view.addSubview(target)
        let done = expectation(description: "end")
        view.playKeyframes(of: "a", onto: target) { done.fulfill() }
        wait(for: [done], timeout: 2)
        XCTAssertFalse(view.playKeyframes(of: "missing", onto: target))
    }

    func testTheMirrorCopiesCornerRadiusAndStopsIt() throws {
        let view = try mirrorPage(#"cornerRadius: [12, 0], duration: 0.05, curve: "easeOut""#)
        let layer = CALayer()
        layer.frame = CGRect(x: 0, y: 0, width: 20, height: 20)
        try XCTUnwrap(view.layer).addSublayer(layer)
        XCTAssertTrue(view.playKeyframes(of: "a", onto: layer))
        let radius = try XCTUnwrap(layer.animation(forKey: "loom.mirror.cornerRadius") as? CAKeyframeAnimation)
        XCTAssertEqual(radius.values?.compactMap { ($0 as? NSNumber)?.doubleValue }, [12, 0])
        XCTAssertNil(layer.animation(forKey: "loom.mirror.transform"))
        layer.removeKeyframes()
        XCTAssertNil(layer.animation(forKey: "loom.mirror.cornerRadius"))
    }

    func testTheMirrorPlaysOnALayerAndKeepsItWhenAViewStops() throws {
        let view = try mirrorPage(#"x: [10, 0], y: [5, 0], scaleX: [2, 1], scaleY: [0.5, 1], duration: 0.05"#)
        let root = try XCTUnwrap(view.layer)
        let layer = CALayer(), upward = CALayer(), other = layerBackedView()
        other.frame = CGRect(x: 0, y: 0, width: 20, height: 20)
        for target in [layer, upward] {
            target.frame = CGRect(x: 0, y: 0, width: 20, height: 20)
            root.addSublayer(target)
        }
        view.addSubview(other)
        XCTAssertTrue(view.playKeyframes(of: "a", onto: layer))
        XCTAssertTrue(view.playKeyframes(of: "a", onto: upward, flipped: false))
        XCTAssertTrue(view.playKeyframes(of: "a", onto: other))
        let first = try XCTUnwrap((layer.animation(forKey: "loom.mirror.transform") as? CAKeyframeAnimation)?.values?.first as? NSValue).caTransform3DValue
        XCTAssertEqual(first.m11, 2, accuracy: 1e-9)
        XCTAssertEqual(first.m22, 0.5, accuracy: 1e-9)
        XCTAssertEqual(first.m41, 10, accuracy: 1e-9)
        XCTAssertEqual(first.m42, 5, accuracy: 1e-9)
        let mirrored = try XCTUnwrap((upward.animation(forKey: "loom.mirror.transform") as? CAKeyframeAnimation)?.values?.first as? NSValue).caTransform3DValue
        XCTAssertEqual(mirrored.m42, -5, accuracy: 1e-9)
        other.removeKeyframes()
        XCTAssertEqual([layer, upward].filter { $0.animation(forKey: "loom.mirror.transform") != nil }.count, 2)
        upward.removeKeyframes()
        XCTAssertNil(upward.animation(forKey: "loom.mirror.transform"))
        XCTAssertNotNil(layer.animation(forKey: "loom.mirror.transform"))
        XCTAssertFalse(view.playKeyframes(of: "missing", onto: layer))
        XCTAssertNil(layer.animation(forKey: "loom.mirror.transform"))
    }

    func testReduceMotionPopsTheWindowWithoutScaling() throws {
        let window = keepWindow(frame: NSRect(x: 0, y: 0, width: 100, height: 100))
        let content = try XCTUnwrap(window.contentView)
        content.wantsLayer = true
        hold(LoomOverlayWindow.reducesMotion, { true }) { LoomOverlayWindow.reducesMotion = $0 }
        LoomWindowPop.show(window, content: content)
        XCTAssertNil(content.layer?.animation(forKey: LoomWindowPop.key))
        XCTAssertTrue(window.isVisible)
        window.orderOut(nil)
        LoomOverlayWindow.reducesMotion = { false }
        LoomWindowPop.show(window, content: content)
        let pop = try XCTUnwrap(content.layer?.animation(forKey: LoomWindowPop.key) as? CABasicAnimation)
        XCTAssertEqual(try XCTUnwrap(pop.fromValue as? NSValue).caTransform3DValue.m11, 1.04, accuracy: 1e-9)
        XCTAssertEqual(pop.duration, 0.3)
    }

    func testShowingDuringAHideKeepsTheWindowOnScreen() throws {
        let window = keepWindow(frame: NSRect(x: 0, y: 0, width: 100, height: 100))
        let content = try XCTUnwrap(window.contentView)
        content.wantsLayer = true
        window.orderFront(nil)
        let done = expectation(description: "hide finished")
        LoomWindowPop.hide(window, content: content, duration: 0.05) { done.fulfill() }
        LoomWindowPop.show(window, content: content, fade: 0.01, scaleDuration: 0.01)
        wait(for: [done], timeout: 2)
        XCTAssertTrue(window.isVisible)
    }

    func testAPageHeldForACommitGoesWithItsParentBeforeAnyEvent() {
        final class Page {
            let parent = layerBackedView(), list = layerBackedView()
            init() { parent.addSubview(list) }
            deinit { list.removeFromSuperview() }
        }
        let window = keepWindow(frame: NSRect(x: 0, y: 0, width: 100, height: 100))
        weak var parent: AnyObject?
        var isAlive = true
        autoreleasepool {
            autoreleasepool {
                let page = Page()
                parent = page.parent
                window.contentView?.addSubview(page.parent)
                LoomHostCommit.after { page.parent.removeFromSuperview() }
            }
            CFRunLoopRunInMode(.defaultMode, 0.05, false)
            isAlive = parent != nil
        }
        XCTAssertFalse(isAlive)
    }

    func testBeforeNextWaitRunsOnceAfterTheCurrentTurn() {
        var runs = 0
        LoomOverlayWindow.beforeNextWait { runs += 1 }
        XCTAssertEqual(runs, 0)
        awaitMain(after: 0.05)
        XCTAssertEqual(runs, 1)
    }

    func testHidingPopsTheWindowOutAndRestoresItsAlpha() throws {
        let window = keepWindow(frame: NSRect(x: 0, y: 0, width: 100, height: 100), style: [.titled, .closable, .miniaturizable])
        let content = try XCTUnwrap(window.contentView)
        content.wantsLayer = true
        window.orderFront(nil)
        hold(LoomOverlayWindow.reducesMotion, { false }) { LoomOverlayWindow.reducesMotion = $0 }
        let close = window.standardWindowButton(.closeButton)
        LoomWindowPop.fadeInTitlebar(of: window, duration: 0.01)
        let done = expectation(description: "hidden")
        LoomWindowPop.hide(window, content: content, duration: 0.05) { done.fulfill() }
        XCTAssertNotNil(content.layer?.animation(forKey: LoomWindowPop.key))
        wait(for: [done], timeout: 2)
        XCTAssertFalse(window.isVisible)
        XCTAssertEqual(window.alphaValue, 1)
        XCTAssertNil(content.layer?.animation(forKey: LoomWindowPop.key))
        XCTAssertEqual(close?.alphaValue ?? 1, 1)
    }
}
