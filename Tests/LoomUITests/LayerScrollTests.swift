import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
import LoomCoreAnimation
@testable import LoomUI

final class LayerScrollTests: VisibleWindowTestCase {
    private var clock = Date().timeIntervalSince1970

    private func source(_ modifier: String = "", rows: Int = 60) -> String {
        """
        state name = "x"
        ScrollView {
            VStack(spacing: 0) {
                for i in range(4) { Text("Row \\(i)").frame(height: 40).fillWidth().id("r\\(i)") }
                TextField("Name", text: $name).frame(height: 30).fillWidth().id("name")
                for i in range(\(rows)) { Text("Tail \\(i)").frame(height: 40).fillWidth() }
            }
        }\(modifier)
        """
    }

    private func make(_ source: String) throws -> (LoomMacPageView, NSWindow) {
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 400))
        let view = try openPage(source, width: 300, height: 400)
        window.contentView = view
        view.updateNow()
        return (view, window)
    }

    private func appKitStretch(_ pulled: CGFloat, clip: CGFloat) -> CGFloat {
        -floor(clip * (1 - 1 / (1 + 0.075 * pulled / clip)))
    }

    private func wheel(_ view: LoomMacPageView, _ event: NSEvent, at p: CGPoint) {
        clock = Date().timeIntervalSince1970
        view.scrollWheel(with: event, at: p)
        _ = view.display.advance(to: clock)
    }

    private func settle(_ view: LoomMacPageView) {
        for _ in 0..<120 {
            clock += 1.0 / 120
            _ = view.display.advance(to: clock)
        }
    }

    func testScrollsOnLayersWithoutAnNSScrollView() throws {
        let (view, _) = try make(source())
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, toOffset: 120, animated: false)
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, 120)
        func views(_ v: NSView) -> [NSView] { v.subviews + v.subviews.flatMap(views) }
        XCTAssertTrue(views(view).allSatisfy { !($0 is NSScrollView) && !($0 is NSClipView) })
    }

    func testPullingPastTheTopIsARealNegativeOffsetThatSpringsBack() throws {
        let (view, _) = try make(source())
        let scroll = try XCTUnwrap(view.firstScroll())
        var seen: [CGFloat] = []
        view.followPageScroll { seen.append($0.scrollOffset.y) }
        let p = CGPoint(x: 100, y: 100)
        wheel(view, try gesture(0, phase: 1), at: p)
        for _ in 0..<5 { wheel(view, try gesture(40), at: p) }
        let x: CGFloat = 200
        let expected = appKitStretch(x, clip: scroll.frame.height)
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, expected, "the rubber band is AppKit's whole-point hyperbolic curve of the drag past the edge")
        XCTAssertLessThan(try XCTUnwrap(view.pageScroll).scrollOffset.y, -10, "the chat list's archive reveal sees y < -10")
        XCTAssertEqual(seen.last ?? 0, try XCTUnwrap(view.pageScroll).scrollOffset.y, "scroll observers see the stretched offset")
        let row = try XCTUnwrap(view.pageRect(id: "r0"))
        XCTAssertEqual(row.minY, -expected, accuracy: 0.5)
        wheel(view, try gesture(0, phase: 4), at: p)
        clock += 1.0 / 60
        _ = view.display.advance(to: clock)
        XCTAssertLessThan(try XCTUnwrap(view.pageScroll).scrollOffset.y, 0)
        XCTAssertGreaterThan(try XCTUnwrap(view.pageScroll).scrollOffset.y, expected, "the spring moves towards the edge")
        settle(view)
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, 0, "release springs back to the edge")
    }

    func testPushingBackFromAStretchUnwindsItBeforeScrolling() throws {
        let (view, _) = try make(source())
        let p = CGPoint(x: 100, y: 100)
        wheel(view, try gesture(0, phase: 1), at: p)
        wheel(view, try gesture(60), at: p)
        XCTAssertLessThan(try XCTUnwrap(view.pageScroll).scrollOffset.y, 0)
        wheel(view, try gesture(-60), at: p)
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, 0, accuracy: 0.5)
        wheel(view, try gesture(-30), at: p)
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, 30, accuracy: 0.5)
    }

    func testElasticPicksTheEdgesThatStretch() throws {
        let (view, _) = try make(source(".elastic(\"bottom\")"))
        let scroll = try XCTUnwrap(view.firstScroll())
        let p = CGPoint(x: 100, y: 100)
        wheel(view, try gesture(0, phase: 1), at: p)
        wheel(view, try gesture(80), at: p)
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, 0, "the top edge is stiff")
        view.scroll(scroll, toOffset: scroll.maxScrollOffset, animated: false)
        wheel(view, try gesture(-80), at: p)
        XCTAssertGreaterThan(try XCTUnwrap(view.pageScroll).scrollOffset.y, scroll.maxScrollOffset + 2, "the bottom edge stretches")

        let (none, _) = try make(source(".elastic(\"none\")"))
        wheel(none, try gesture(0, phase: 1), at: p)
        wheel(none, try gesture(80), at: p)
        XCTAssertEqual(try XCTUnwrap(none.pageScroll).scrollOffset.y, 0)
    }

    func testAShortListStillBouncesUnderATrackpadButNotUnderAMouseWheel() throws {
        let (view, _) = try make(source(rows: 2))
        let scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertLessThanOrEqual(scroll.contentSize.height, scroll.frame.height)
        let p = CGPoint(x: 100, y: 100)
        wheel(view, try gesture(0, phase: 1), at: p)
        wheel(view, try gesture(80), at: p)
        XCTAssertLessThan(try XCTUnwrap(view.pageScroll).scrollOffset.y, -2)
        wheel(view, try gesture(0, phase: 4), at: p)
        settle(view)
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, 0)
        wheel(view, LoomUITests.wheel(dy: 3, lines: true), at: p)
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, 0)
    }

    func testNativeViewsRideTheContentThroughScrollAndStretch() throws {
        let (view, _) = try make(source())
        let scroll = try XCTUnwrap(view.firstScroll())
        let p = CGPoint(x: 100, y: 100)
        func top() throws -> CGFloat { try XCTUnwrap(view.pageRect(id: "name")).minY }
        func rowTop() throws -> CGFloat { try XCTUnwrap(view.pageRect(id: "r2")).minY }
        let initialRow = try rowTop()
        let rest = try top()
        wheel(view, try gesture(0, phase: 1), at: p)
        wheel(view, try gesture(-50), at: p)
        XCTAssertEqual(try top(), rest - 50, accuracy: 0.5)
        XCTAssertEqual(try top() - rest, try rowTop() - initialRow, accuracy: 0.01)
        view.scroll(scroll, toOffset: 0, animated: false)
        wheel(view, try gesture(60), at: p)
        XCTAssertLessThan(try XCTUnwrap(view.pageScroll).scrollOffset.y, 0)
        XCTAssertEqual(try top(), rest - (try XCTUnwrap(view.pageScroll).scrollOffset.y), accuracy: 0.5, "the field bounces with the rows")
    }

    func testTouchDownCatchesProgrammaticFlightBeforeFirstDelta() throws {
        let (view, window) = try make(source())
        defer { window.close() }
        view.jumpRows(in: "", to: 1600, duration: 10, timing: .named("linear"))
        view.updateNow()
        _ = view.display.advance(to: Date().timeIntervalSince1970 + 0.05)
        let shown = try XCTUnwrap(view.pageScroll).scrollOffset.y
        wheel(view, try gesture(0, phase: 1), at: CGPoint(x: 100, y: 100))
        XCTAssertNil(LoomPageScroll(view.session.handle)?.goal)
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, shown, accuracy: 2)
        wheel(view, try gesture(-25), at: CGPoint(x: 100, y: 100))
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, shown + 25, accuracy: 2)
    }

    func testAPageStaysWithinTheContentInsets() throws {
        let (view, window) = try make(source(".contentInsets(top: 136, bottom: 20)"))
        defer { window.close() }
        let pageDown = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: true, keyCode: 121))
        view.keyDown(with: pageDown)
        view.updateNow()
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, 220)
        click(view, CGPoint(x: 295, y: 390))
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, 440)
    }

    private func thumb(_ view: LoomMacPageView) throws -> CALayer {
        var layers = [try XCTUnwrap(view.layer)]
        while let layer = layers.popLast() {
            if layer.frame.width > 0, layer.frame.width < 10, layer.frame.height > 10, layer.frame.maxX > 285 { return layer }
            layers += layer.sublayers ?? []
        }
        return try XCTUnwrap(nil, "Missing scroll thumb")
    }

    func testTheKnobWidensUnderThePointer() throws {
        let (view, _) = try make(source())
        wheel(view, try gesture(-20, phase: 1), at: CGPoint(x: 100, y: 100))
        let thin = try thumb(view).frame
        XCTAssertEqual(thin.width, LoomScroller.width)
        hoverPointer(view, CGPoint(x: 295, y: 50))
        view.updateNow()
        let wide = try thumb(view)
        XCTAssertEqual(wide.frame.width, LoomScroller.hoverWidth)
        XCTAssertEqual(wide.frame.maxX, thin.maxX)
        XCTAssertEqual(wide.opacity, 1)
        hoverPointer(view, CGPoint(x: 100, y: 50))
        view.updateNow()
        XCTAssertEqual(try thumb(view).frame.width, LoomScroller.width)
    }

    func testVisualOffsetReadsThePresentedContent() throws {
        let (view, _) = try make(source())
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, toOffset: 120, animated: false)
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, 120, accuracy: 0.5)
    }

    func testASkinTrackClearsTheHostChromeAndKeepsItsOwnGaps() throws {
        let saved = LoomScrollIndicator.style
        defer { LoomScrollIndicator.style = saved }
        LoomScrollIndicator.style = LoomScrollIndicator.Style(width: 4, radius: 2, inset: 3, day: nil, night: nil, top: 6, bottom: 6, hoverWidth: 4)
        let (view, _) = try make(source())
        view.setScrollInsets(top: 56, bottom: 20)
        view.updateNow()
        wheel(view, try gesture(-1, phase: 1), at: CGPoint(x: 100, y: 100))
        let top = try thumb(view).frame
        XCTAssertEqual(top.minY, 62, accuracy: 0.5)
        XCTAssertEqual(top.width, 4)
        XCTAssertEqual(top.maxX, 297)
        view.jumpRows(in: "", to: try XCTUnwrap(view.pageScroll).maxScrollOffset, duration: 0)
        view.updateNow()
        XCTAssertEqual(try thumb(view).frame.maxY, 374, accuracy: 0.5)
        hoverPointer(view, CGPoint(x: 295, y: 120))
        XCTAssertEqual(try thumb(view).frame.width, 4)
    }

    func testASkinSetsHowLongTheKnobStaysAndFades() throws {
        let saved = LoomScrollIndicator.style
        defer { LoomScrollIndicator.style = saved }
        LoomScrollIndicator.style = LoomScrollIndicator.Style(width: 4, radius: 2, inset: 3, day: nil, night: nil, hold: 2, fade: 0.15)
        let (view, _) = try make(source())
        wheel(view, try gesture(-30, phase: 1), at: CGPoint(x: 100, y: 100))
        let bar = try thumb(view)
        let fade = try XCTUnwrap(bar.animation(forKey: "opacity") as? CAKeyframeAnimation)
        XCTAssertEqual(fade.beginTime - bar.convertTime(CACurrentMediaTime(), from: nil), 2, accuracy: 0.1)
        XCTAssertEqual(fade.duration, 0.15)
        XCTAssertEqual(fade.values as? [Double], [1, 0])
    }

    func testTheFirstWholePointOfStretchAppearsAfterTheDeadZone() throws {
        let (view, _) = try make(source())
        let p = CGPoint(x: 100, y: 100)
        wheel(view, try gesture(0, phase: 1), at: p)
        for _ in 0..<3 { wheel(view, try gesture(4), at: p) }
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, 0, "12 pt of pull stays inside the dead zone of 13.4 pt")
        wheel(view, try gesture(4), at: p)
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, -1)
    }

    func testADragThatStartsAtTheTopEdgeIsRubberBandedFromTheFirstDelta() throws {
        let (view, _) = try make(source())
        let scroll = try XCTUnwrap(view.firstScroll())
        let p = CGPoint(x: 100, y: 100)
        for round in 0..<2 {
            wheel(view, try gesture(0, phase: 128), at: p)
            wheel(view, try gesture(4, phase: 1), at: p)
            for _ in 0..<49 { wheel(view, try gesture(4), at: p) }
            let expected = appKitStretch(200, clip: scroll.frame.height)
            XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, expected, "round \(round)")
            wheel(view, try gesture(0, phase: 4), at: p)
            settle(view)
            XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, 0)
        }
    }
}
