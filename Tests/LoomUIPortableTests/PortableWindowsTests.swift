#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomCoreAnimation
@testable import LoomNavigation
@_spi(LoomDesktop) @testable import LoomUI
import XCTest

final class PortableWindowsTests: XCTestCase {
    private final class Presenter: LoomWindowPresenter {
        var log: [String] = []
        func present(_ window: LoomPresentedWindow) { log.append("present \(window.name)") }
        func withdraw(_ window: LoomPresentedWindow) { log.append("withdraw \(window.name)") }
        func activate(_ window: LoomPresentedWindow) { log.append("activate \(window.name)") }
        func place(_ window: LoomPresentedWindow, _ frame: CGRect) { log.append("place \(Int(frame.minX)) \(Int(frame.width))") }
        func setFullScreen(_ window: LoomPresentedWindow, _ full: Bool) { log.append("full \(full)") }
        func setOnTop(_ window: LoomPresentedWindow, _ onTop: Bool) { log.append("top \(onTop)") }
        func limit(_ window: LoomPresentedWindow) { log.append("limit \(Int(window.minSize.width))") }
        func drag(_ window: LoomPresentedWindow) { log.append("drag") }
    }

    private final class Window: LoomPresentedWindow {
        var seen: [String] = []
        override func shownChanged(_ shown: Bool) { seen.append(shown ? "shown" : "hidden") }
        override func fullScreenChanged(_ full: Bool) { seen.append("full \(full)") }
        override func willClose() { seen.append("closing") }
    }

    private let presenter = Presenter()
    private let window = Window(size: CGSize(width: 200, height: 100))

    override func setUp() { LoomPresentedWindow.presenter = presenter }
    override func tearDown() { LoomPresentedWindow.presenter = nil }

    func testAWindowTellsItsPresenterWhatToShow() {
        window.name = "Sample"
        window.isKeyWindow = false
        window._canBecomeKey = false
        window.makeKeyAndOrderFront(nil)
        XCTAssertFalse(window.isKeyWindow)
        window._canBecomeKey = true
        window.makeKeyAndOrderFront(nil)
        XCTAssertTrue(window.isKeyWindow)
        window.setFrameOrigin(CGPoint(x: 5, y: 6))
        window.slide(by: CGSize(width: 10, height: 0))
        window.toggleFullScreen(nil)
        window.orderOut(nil)
        XCTAssertEqual(presenter.log, ["present Sample", "present Sample", "activate Sample", "place 5 200", "place 15 200", "full true", "withdraw Sample"])
        XCTAssertEqual(window.seen, ["shown", "shown", "full true", "hidden"])
        XCTAssertFalse(window.isVisible)
    }

    func testAWindowThatRefusesToCloseStays() {
        window.closeInterceptor = { true }
        window.close()
        XCTAssertEqual(window.seen, [])
        window.closeInterceptor = nil
        window.close()
        XCTAssertEqual(window.seen, ["closing", "hidden"])
    }

    func testTheSystemClosesAndTurnsAWindowWithoutBeingAskedBack() {
        window.closeInterceptor = { true }
        window.turned(fullScreen: true)
        window.turned(fullScreen: true)
        window.closedBySystem()
        window.closedBySystem()
        XCTAssertEqual(presenter.log, [])
        XCTAssertEqual(window.seen, ["full true", "closing", "hidden"])
        XCTAssertFalse(window.isVisible)
    }

    func testAWindowAnnouncesThatItClosesWhoeverClosesIt() {
        var told = 0
        let observer = NotificationCenter.default.observe(LoomPresentedWindow.willCloseNotification, of: window) { told += 1 }
        defer { NotificationCenter.default.removeObserver(observer) }
        window.isVisible = true
        window.closedBySystem()
        XCTAssertEqual(told, 1)
        window.closedBySystem()
        XCTAssertEqual(told, 1)
        window.close()
        XCTAssertEqual(told, 2)
    }

    func testAWindowResizedPastItsLimitsAsksForTheNearestAllowedSizeOnce() {
        var changes = 0, ends = 0
        (window.onFrameChange, window.onResizeEnd) = ({ changes += 1 }, { ends += 1 })
        window.limits.maximum = CGSize(width: 400, height: 400)
        window.limits.aspectRatio = CGSize(width: 2, height: 1)
        presenter.log = []
        func resize(_ width: CGFloat, _ height: CGFloat, _ end: LoomPresentedWindow.ResizeEnd = .pulled) {
            window.root.frame.size = CGSize(width: width, height: height)
            window.resizedBySystem()
            window.resizeEnded(end)
        }
        resize(700, 200)
        XCTAssertEqual(presenter.log, ["place 0 400"])
        XCTAssertEqual([changes, ends], [1, 1])
        resize(400, 200, .given)
        XCTAssertEqual(presenter.log, ["place 0 400"])
        XCTAssertEqual([changes, ends], [2, 1])
        resize(300, 200)
        XCTAssertEqual(presenter.log, ["place 0 400", "place 0 300"])
    }

    func testAWindowThatTheSystemKeepsTooLargeIsAskedTwiceUntilTheUserPullsItAgain() {
        window.limits.maximum = CGSize(width: 100, height: 100)
        presenter.log = []
        for (width, end, asked) in [(300, .pulled, 1), (301, .given, 2), (302, .given, 2), (303, .carried, 3)] as [(CGFloat, LoomPresentedWindow.ResizeEnd, Int)] {
            window.root.frame.size.width = width
            window.resizeEnded(end)
            XCTAssertEqual(presenter.log, Array(repeating: "place 0 100", count: asked))
        }
        window.turned(fullScreen: true)
        window.resizeEnded(.pulled)
        XCTAssertEqual(presenter.log.count, 3)
    }

    func testOneCorrectionDoesNotLeadToAnother() {
        window.setFrame(CGRect(x: 0, y: 0, width: 320, height: 180), display: true)
        window.limits.aspectRatio = CGSize(width: 16, height: 9)
        presenter.log = []
        window.frame.size.height = (window.frame.width / 1.7778).rounded(.down)
        window.resizeEnded(.given)
        XCTAssertEqual(window.frame.size, CGSize(width: 320, height: 179))
        XCTAssertEqual(presenter.log, [])
    }

    func testTheLeastSizeIsOneOfTheLimits() {
        window.minSize = CGSize(width: 150, height: 50)
        XCTAssertEqual(window.limits.minimum, CGSize(width: 150, height: 50))
        window.limits.minimum.width = 170
        XCTAssertEqual(window.minSize, CGSize(width: 170, height: 50))
        XCTAssertEqual(presenter.log, ["limit 150", "limit 170"])
    }

    func testTheFirstPullStartsFromTheFrameThatWasShown() {
        window.limits.aspectRatio = CGSize(width: 2, height: 1)
        window.orderOut(nil)
        window.frame = CGRect(x: 50, y: 10, width: 400, height: 100)
        window.orderFront(nil)
        presenter.log = []
        window.frame = CGRect(x: 50, y: 10, width: 400, height: 150)
        window.resizeEnded(.pulled)
        XCTAssertEqual(presenter.log, ["place 50 300"])
    }

    func testAWindowMovedByTheUserHoldsItsNewEdges() {
        window.setFrame(CGRect(x: 10, y: 10, width: 200, height: 100), display: true)
        window.isBorderless = true
        window.limits.minimum = CGSize(width: 150, height: 50)
        window.origin = CGPoint(x: 60, y: 10)
        window.movedBySystem()
        window.frame = CGRect(x: 160, y: 10, width: 100, height: 100)
        window.resizeEnded(.pulled)
        XCTAssertEqual(presenter.log, ["place 10 200", "limit 150", "place 110 150"])
    }

    func testTheAppSizesAWindowWithoutLimitsAndHearsIt() {
        var frames: [CGRect] = []
        window.onFrameChange = { [weak window] in window.map { frames.append($0.frame) } }
        window.limits.minimum = CGSize(width: 150, height: 50)
        let small = CGRect(x: 1, y: 2, width: 30, height: 20)
        window.setFrame(small, display: true)
        window.setFrame(small, display: true)
        XCTAssertEqual(frames, [small])
    }

    func testAWindowIsDraggedAndKeptOnTop() {
        window.staysOnTop = true
        window.staysOnTop = true
        window.drag()
        window.staysOnTop = false
        XCTAssertEqual(presenter.log, ["top true", "drag", "top false"])
    }

    func testContentFillsTheWindowAndFollowsItsSize() {
        let first = LoomHostView(frame: .zero), second = LoomHostView(frame: .zero)
        window.fill(with: first)
        window.fill(with: second)
        XCTAssertNil(first.superview)
        window.setFrame(CGRect(x: 0, y: 0, width: 320, height: 240), display: true)
        XCTAssertEqual(second.frame, CGRect(x: 0, y: 0, width: 320, height: 240))
    }

    func testAPopoverSurfaceGivesTheViewBackAsItWas() throws {
        let view = LoomHostView(frame: CGRect(x: 1, y: 2, width: 3, height: 4))
        (view.cornerRadius, view.masksToBounds, view.autoresizingMask) = (2, false, .width)
        let surface = LoomPopoverSurface(view, in: window.root, frame: CGRect(x: 10, y: 10, width: 50, height: 40), corner: 8, background: .white)
        XCTAssertTrue(view.superview === window.root)
        XCTAssertEqual(view.frame, CGRect(x: 10, y: 10, width: 50, height: 40))
        XCTAssertEqual(view.cornerRadius, 8)
        XCTAssertEqual(view.backgroundColor, .white)
        surface.move(to: CGRect(x: 20, y: 30, width: 60, height: 40), corner: 8)
        let shade = try XCTUnwrap(window.root.subviews.first as? LoomLayerView)
        XCTAssertTrue(shade.hosted is LoomMenuShadowLayer && shade.isEventLess)
        XCTAssertEqual([shade.frame, view.frame], [CGRect](repeating: CGRect(x: 20, y: 30, width: 60, height: 40), count: 2))
        surface.appear(.classic, from: .zero, of: window.root) { _ in }
        XCTAssertEqual(view.alphaValue, 1)
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 40, y: 50)) === view)
        surface.fade {}
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 40, y: 50)) === window.root)
        surface.appear(.classic, from: .zero, of: window.root) { _ in }
        XCTAssertTrue(window.root.hitTest(CGPoint(x: 40, y: 50)) === view)
        surface.fade {}
        surface.remove()
        XCTAssertTrue(view.userInteractionEnabled)
        XCTAssertTrue(view.superview == nil && window.root.subviews.isEmpty)
        XCTAssertEqual(view.frame, CGRect(x: 1, y: 2, width: 3, height: 4))
        XCTAssertEqual(view.cornerRadius, 2)
        XCTAssertFalse(view.masksToBounds)
        XCTAssertEqual(view.backgroundColor.alpha, 0)
    }

    private func timed(_ check: (_ pass: (Double) -> Void) throws -> Void) rethrows {
        var now = max(LoomHostClock.now, LoomHostMotion.latest)
        LoomHostMotion.now = { now }
        defer {
            window.root.subviews.forEach { $0.removeFromSuperview() }
            now += 1000
            LoomHostMotion.advance(to: now)
            LoomHostMotion.now = { LoomHostClock.now }
        }
        try check { seconds in
            now += seconds
            LoomHostMotion.advance(to: now)
        }
    }

    private func assert(_ frame: CGRect?, _ expected: CGRect, line: UInt = #line) {
        guard let frame else { return XCTFail("no frame", line: line) }
        for (got, wanted) in [(frame.minX, expected.minX), (frame.minY, expected.minY), (frame.width, expected.width), (frame.height, expected.height)] { XCTAssertEqual(got, wanted, accuracy: 1e-6, line: line) }
    }

    private func popover(_ frame: CGRect = CGRect(x: 60, y: 10, width: 100, height: 60)) throws -> (surface: LoomPopoverSurface, view: LoomHostView, shadow: LoomLayerView, button: LoomHostView) {
        let button = LoomHostView(frame: CGRect(x: 10, y: 70, width: 40, height: 20)), view = LoomHostView(frame: .zero)
        window.root.addSubview(button)
        let surface = LoomPopoverSurface(view, in: window.root, frame: frame, corner: 8, background: .white)
        return (surface, view, try XCTUnwrap(window.root.subviews.lazy.compactMap { $0 as? LoomLayerView }.first), button)
    }

    private let spring = { (response: Double, seconds: Double) in CGFloat((1 + 2 * Double.pi / response * seconds) * exp(-2 * Double.pi / response * seconds)) }

    func testAPopoverGrowsOutOfItsSource() throws {
        try timed { pass in
            let (surface, view, shadow, button) = try popover(), whole = view.frame
            var ends: [Bool] = []
            surface.appear(.classic, from: CGRect(x: 10, y: 5, width: 20, height: 10), of: button) { ends.append($0) }
            for seconds in [0, 0.1, 0.05] {
                pass(seconds)
                let left = spring(0.4, seconds == 0 ? 0 : seconds == 0.1 ? 0.1 : 0.15), size = CGSize(width: 100 * (1 - 0.9 * left), height: 60 * (1 - 0.9 * left))
                let expected = CGRect(x: 110 - 80 * left - size.width / 2, y: 40 + 40 * left - size.height / 2, width: size.width, height: size.height)
                assert(view.shownFrame, expected)
                XCTAssertEqual(shadow.hosted.shownFrame.offsetBy(dx: whole.minX, dy: whole.minY).midX, expected.midX, accuracy: 1e-6)
                XCTAssertEqual(shadow.hosted.shownScale.width, view.shownScale.width, accuracy: 1e-6)
                XCTAssertEqual(shadow.hosted.shownOpacity, view.shownOpacity, accuracy: 1e-6)
                XCTAssertEqual(view.shownOpacity == 0, seconds == 0)
                XCTAssertEqual(ends, [])
            }
            pass(0.06)
            XCTAssertEqual(ends, [true])
            XCTAssertNotEqual(view.shownFrame, whole)
            pass(1)
            XCTAssertEqual(view.shownFrame, whole)
            XCTAssertEqual(view.shownOpacity, 1)
        }
    }

    private func assert(_ view: LoomHostView, shows part: CGRect, line: UInt = #line) {
        assert(view.shownFrame, part, line: line)
        assert(view.shownContent?.offsetBy(dx: view.shownFrame.minX, dy: view.shownFrame.minY), view.frame, line: line)
    }

    func testAPopoverIsUncoveredFromItsSource() throws {
        try timed { pass in
            let (surface, view, shadow, button) = try popover(), whole = view.frame
            var ends: [Bool] = []
            surface.appear(.reveal, from: button.bounds, of: button) { ends.append($0) }
            for seconds in [0, 0.05] {
                pass(seconds)
                let left = spring(0.25, seconds)
                assert(view, shows: CGRect(x: 60 - 50 * left, y: 10 + 60 * left, width: 100 - 60 * left, height: 60 - 40 * left))
                XCTAssertEqual(view.frame, whole)
                XCTAssertEqual(view.shownOpacity, 1)
                XCTAssertEqual(shadow.hosted.shownFrame, shadow.hosted.frame)
                XCTAssertEqual(shadow.hosted.shownOpacity == 0, seconds == 0)
            }
            XCTAssertEqual(ends, [])
            pass(1)
            XCTAssertEqual(ends, [true])
            XCTAssertEqual(view.shownFrame, whole)
            XCTAssertNil(view.shownContent)
        }
    }

    func testAnInterruptedRevealGoesOnFromItsPresentation() throws {
        try timed { pass in
            let (surface, view, _, button) = try popover(), layer = try XCTUnwrap(view.layer)
            surface.appear(.reveal, from: button.bounds, of: button) { _ in }
            pass(0)
            pass(0.05)
            let seen = try XCTUnwrap(layer.presentation()).bounds, frame = view.shownFrame, content = try XCTUnwrap(view.shownContent)
            assert(seen, CGRect(x: frame.minX - view.frame.minX, y: frame.minY - view.frame.minY, width: frame.width, height: frame.height))
            layer.apply(.named("linear", 1), keyPath: "bounds", from: seen, to: layer.bounds, key: "popoverBounds")
            pass(0)
            assert(view.shownFrame, frame)
            assert(view.shownContent, content)
            surface.remove()
        }
    }

    func testAPopoverIsUncoveredFromItsCornerFasterAcrossThanDown() throws {
        try timed { pass in
            let (surface, view, shadow, button) = try popover(), whole = view.frame
            var ends: [Bool] = []
            surface.appear(.bottomRight, from: button.bounds, of: button) { ends.append($0) }
            for (step, seconds) in [0, 0.03, 0.06, 0.12, 0.15].enumerated() {
                pass(step == 0 ? 0 : seconds - [0, 0.03, 0.06, 0.12, 0.15][step - 1])
                func left(_ duration: Double) -> CGFloat { CGFloat(1 - LoomAnimationTiming.bezier(0, 0.55, 0.45, 1, min(1, seconds / duration))) }
                let across = 50 * left(0.12), down = 42 * left(0.18)
                assert(view, shows: CGRect(x: 60 + across, y: 10 + down, width: 100 - across, height: 60 - down))
                XCTAssertEqual(view.shownOpacity, 1 - Double(left(0.06)), accuracy: 1e-6)
                XCTAssertEqual(shadow.hosted.shownOpacity, 1 - Double(left(0.2)), accuracy: 1e-6)
                XCTAssertEqual(shadow.hosted.shownFrame, shadow.hosted.frame)
            }
            XCTAssertEqual(ends, [])
            pass(0.04)
            XCTAssertEqual(view.shownFrame, whole)
            XCTAssertNil(view.shownContent)
            XCTAssertEqual(ends, [])
            pass(0.011)
            XCTAssertEqual(ends, [true])
            XCTAssertFalse(LoomHostMotion.isRunning)
        }
    }

    func testAPopoverSettlesAsLongAsOnTheMac() throws {
        for (motion, seconds) in [(LoomPopoverSurface.Motion.classic, 0.6), (.reveal, 0.4)] {
            try timed { pass in
                let whole = CGRect(x: 0, y: 0, width: 360, height: 400), (surface, view, shadow, button) = try popover(whole)
                var ends: [Bool] = []
                surface.appear(motion, from: button.bounds.offsetBy(dx: 400, dy: 400), of: button) { ends.append($0) }
                pass(seconds - 0.01)
                let near = view.shownFrame
                XCTAssertNotEqual(near, whole)
                for gap in [near.minX, near.minY, near.maxX - 360, near.maxY - 400] { XCTAssertEqual(gap, 0, accuracy: 0.7) }
                XCTAssertEqual(ends, motion == .reveal ? [] : [true])
                XCTAssertTrue(LoomHostMotion.isRunning)
                pass(0.011)
                XCTAssertEqual(ends, [true])
                XCTAssertEqual(view.shownFrame, whole)
                XCTAssertEqual(shadow.hosted.shownFrame, shadow.hosted.frame)
                XCTAssertFalse(LoomHostMotion.isRunning)
                surface.remove()
            }
        }
    }

    func testAPopoverTakesANewColourWhileItIsUncovered() throws {
        let black = LoomColor(red: 0, green: 0, blue: 0, alpha: 1)
        for own in [LoomColor.clear, LoomColor(red: 1, green: 0, blue: 0, alpha: 1)] {
            for closes in [false, true] {
                try timed { pass in
                    let view = LoomHostView(frame: .zero)
                    view.backgroundColor = own
                    let surface = LoomPopoverSurface(view, in: window.root, frame: CGRect(x: 60, y: 10, width: 100, height: 60), corner: 8, background: .white)
                    surface.appear(.reveal, from: .zero, of: window.root) { _ in }
                    pass(0.05)
                    surface.tint(black)
                    let shown = own == .clear ? black : own
                    XCTAssertEqual(window.root.subviews.map(\.backgroundColor), [.clear, shown])
                    if !closes { pass(1) }
                    XCTAssertEqual(view.backgroundColor, shown)
                    surface.remove()
                    XCTAssertEqual(view.backgroundColor, own)
                }
            }
        }
    }

    func testAPopoverGrowsOutOfAScrolledOrTurnedSource() throws {
        for (turned, offset) in [(false, 0.0), (false, 30), (true, 30)] {
            for motion in [LoomPopoverSurface.Motion.classic, .reveal] {
                try timed { pass in
                    let scroll = LoomHostView(frame: CGRect(x: 10, y: 20, width: 80, height: 60)), page = LoomHostView(frame: CGRect(x: 0, y: 0, width: 80, height: 200)), button = LoomHostView(frame: CGRect(x: 5, y: 40, width: 20, height: 10))
                    window.root.addSubview(scroll)
                    scroll.addSubview(page)
                    page.addSubview(button)
                    page.setFrameOrigin(CGPoint(x: 0, y: -offset))
                    if turned { scroll.frameCenterRotation = 180 }
                    let (surface, view, _, _) = try popover(), source = turned ? CGRect(x: 65, y: 60, width: 20, height: 10) : CGRect(x: 15, y: 60 - offset, width: 20, height: 10)
                    surface.appear(motion, from: button.bounds, of: button) { _ in }
                    pass(0)
                    if motion == .reveal { assert(view, shows: source) } else { assert(view.shownFrame, CGRect(x: source.midX - 5, y: source.midY - 3, width: 10, height: 6)) }
                    surface.remove()
                }
            }
        }
    }

    func testAWindowClosedWhileAPopoverOpensLeavesNoMotion() throws {
        for motion in [LoomPopoverSurface.Motion.classic, .reveal, .bottomRight] {
            for removes in [true, false] {
                try timed { pass in
                    let (surface, view, shadow, button) = try popover()
                    var ends = 0
                    surface.appear(motion, from: button.bounds, of: button) { _ in ends += 1 }
                    pass(0.05)
                    window.close()
                    if removes { surface.remove() } else { pass(1) }
                    XCTAssertEqual(ends, 1)
                    XCTAssertFalse(LoomHostMotion.isRunning)
                    XCTAssertFalse(view.layer?.isMoving == true || shadow.hosted.isMoving)
                    XCTAssertNil(view.shownContent)
                    XCTAssertEqual(view.superview == nil, removes)
                    XCTAssertEqual(view.backgroundColor, removes ? .clear : .white)
                }
            }
        }
    }

    func testAPopoverThatClosesWhileItOpensLeavesNothingBehind() throws {
        for motion in [LoomPopoverSurface.Motion.classic, .reveal, .bottomRight] {
            try timed { pass in
                let (surface, view, shadow, button) = try popover()
                var ends: [Bool] = [], closed = 0
                surface.appear(motion, from: button.bounds, of: button) { ends.append($0) }
                pass(0.05)
                let shown = view.shownOpacity, shade = shadow.hosted.shownOpacity, frame = view.shownFrame
                surface.fade { closed += 1 }
                XCTAssertEqual(view.shownOpacity, shown, accuracy: 1e-6)
                XCTAssertEqual(shadow.hosted.shownOpacity, shade, accuracy: 1e-6)
                XCTAssertEqual(view.shownFrame, frame)
                pass(0.05)
                XCTAssertLessThan(view.shownOpacity, shown)
                XCTAssertLessThan(shadow.hosted.shownOpacity, shade)
                XCTAssertGreaterThan(view.shownFrame.width, frame.width)
                XCTAssertEqual(closed, 0)
                pass(0.11)
                XCTAssertEqual(closed, 1)
                XCTAssertEqual([view.shownOpacity, shadow.hosted.shownOpacity], [0, 0])
                pass(1)
                XCTAssertFalse(LoomHostMotion.isRunning)
                surface.remove()
                XCTAssertEqual(ends.count, 1)
                XCTAssertEqual(window.root.subviews, [button])
                XCTAssertNil(view.layer?.animationKeys())
                XCTAssertNil(shadow.hosted.animationKeys())
                XCTAssertFalse(LoomHostMotion.isRunning)
                XCTAssertEqual(view.shownFrame, .zero)
                XCTAssertEqual(view.shownOpacity, 1)
            }
        }
    }

    func testAnOpeningReplacedByAnotherReportsItsEndOnce() throws {
        let motions = [LoomPopoverSurface.Motion.classic, .reveal, .bottomRight]
        for first in motions {
            for second in motions {
                try timed { pass in
                    let (surface, view, shadow, button) = try popover(), whole = view.frame
                    var ends: [String] = []
                    surface.appear(first, from: button.bounds, of: button) { _ in ends.append("first") }
                    pass(0.05)
                    surface.appear(second, from: button.bounds, of: button) { ends.append("second \($0)") }
                    pass(1)
                    XCTAssertEqual(ends.sorted(), ["first", "second true"], "\(first) \(second)")
                    XCTAssertEqual(view.shownFrame, whole)
                    XCTAssertEqual([view.shownOpacity, shadow.hosted.shownOpacity], [1, 1])
                    XCTAssertFalse(LoomHostMotion.isRunning)
                }
            }
        }
    }

    func testAPopoverResizedWhileItOpensEndsInItsNewPlace() throws {
        let next = CGRect(x: 50, y: 20, width: 120, height: 50)
        for motion in [LoomPopoverSurface.Motion.classic, .reveal] {
            try timed { pass in
                let (surface, view, shadow, button) = try popover()
                surface.appear(motion, from: button.bounds, of: button) { _ in }
                pass(0.05)
                surface.move(to: next, corner: 9)
                pass(0.05)
                if motion == .reveal {
                    let left = spring(0.25, 0.1)
                    assert(view, shows: CGRect(x: 50 - 50 * left, y: 20 + 60 * left, width: 120 - 60 * left, height: 50 - 40 * left))
                    XCTAssertEqual(view.shownCornerRadius, 9)
                }
                pass(1)
                XCTAssertEqual(view.shownFrame, next)
                XCTAssertEqual(shadow.frame, next)
                XCTAssertEqual(shadow.hosted.shownFrame, shadow.hosted.frame)
                XCTAssertNil(view.shownContent)
            }
        }
    }

    func testAViewRemovedWhileItOpensCanBeShownAgain() throws {
        for motion in [LoomPopoverSurface.Motion.classic, .reveal] {
            try timed { pass in
                let (surface, view, _, button) = try popover()
                var ends: [Bool] = []
                surface.appear(motion, from: button.bounds, of: button) { ends.append($0) }
                pass(0.05)
                surface.remove()
                XCTAssertEqual(ends, [false])
                XCTAssertEqual(view.cornerRadius, 0)
                let frame = CGRect(x: 0, y: 0, width: 80, height: 50), again = LoomPopoverSurface(view, in: window.root, frame: frame, corner: 6, background: .white)
                XCTAssertEqual(view.shownFrame, frame)
                XCTAssertEqual(view.shownOpacity, 1)
                XCTAssertEqual(view.cornerRadius, 6)
                pass(1)
                XCTAssertEqual(view.shownFrame, frame)
                XCTAssertEqual(ends, [false])
                again.remove()
            }
        }
    }

    func testOnlyThePopoverItselfTakesPressesAndASecondOneLiesAbove() throws {
        try timed { pass in
            let (surface, view, _, button) = try popover(), second = LoomHostView(frame: .zero)
            surface.appear(.reveal, from: button.bounds, of: button) { _ in }
            pass(0.02)
            XCTAssertTrue(view.shownFrame.contains(CGPoint(x: 40, y: 75)))
            XCTAssertTrue(window.root.hitTest(CGPoint(x: 40, y: 75)) === button)
            XCTAssertTrue(window.root.hitTest(CGPoint(x: 165, y: 40)) === window.root)
            let other = LoomPopoverSurface(second, in: window.root, frame: CGRect(x: 100, y: 20, width: 90, height: 40), corner: 8, background: .white)
            XCTAssertTrue(window.root.subviews[2] === view)
            XCTAssertEqual(window.root.subviews.count, 5)
            XCTAssertTrue(window.root.subviews.last === second)
            XCTAssertTrue(window.root.hitTest(CGPoint(x: 120, y: 30)) === second)
            other.remove()
            XCTAssertEqual(window.root.subviews.count, 3)
        }
    }

    func testIgnoringMouseEventsSkipsMonitorsAndTheHostUntilReenabled() throws {
        let view = LoomView(document: try LoomCompiler.compile("Rect()"), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        let point = CGPoint(x: 5, y: 5)
        var presses = 0
        view.onHostPrimaryPointer = { _, _ in presses += 1; return true }
        var seen: [LoomEventKind] = []
        let monitor = LoomView.input.monitor([.primaryDown, .moved, .scroll, .keyDown]) { event in
            seen.append(event.eventKind)
            return event.eventKind != .primaryDown
        }
        defer { monitor.cancel() }
        window.ignoresMouseEvents = true
        for kind in [LoomEventKind.primaryDown, .moved, .scroll] {
            XCTAssertFalse(window.send(HostEvent(kind, in: window, at: point)))
        }
        XCTAssertEqual(presses, 0)
        XCTAssertTrue(window.send(HostEvent(.keyDown, in: window, key: 36)))
        XCTAssertEqual(seen, [.keyDown])
        window.ignoresMouseEvents = false
        XCTAssertTrue(window.send(HostEvent(.primaryDown, in: window, at: point)))
        XCTAssertEqual(presses, 1)
        XCTAssertEqual(seen, [.keyDown, .primaryDown])
    }
}
#endif
