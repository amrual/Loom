import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class HorizontalScrollViewTests: XCTestCase {
    static func source(count: Int, reveal: String = "", center: Bool = false) -> String {
        """
        state count = \(count)
        state selected = "\(reveal)"
        ScrollView {
            VStack(spacing: 0) {
                Rect().frame(height: 300).fillWidth()
                ScrollView(.horizontal, reveal: selected\(center ? ", justify: .center" : "")) {
                    Spacer().frame(width: 5)
                    for i in range(count) key i { Rect().frame(width: 90, height: 74).background(.card).id("t\\(i)").onTap { emit("open", i) } }
                    Spacer().frame(width: 10)
                }
                Rect().frame(height: 400).fillWidth()
            }
        }
        """
    }

    func make(count: Int = 12, reveal: String = "", center: Bool = false) throws -> (LoomMacPageView, Element, Element) {
        let view = openPage(document: try LoomCompiler.compile(HorizontalScrollViewTests.source(count: count, reveal: reveal, center: center)), frame: NSRect(x: 0, y: 0, width: 300, height: 400))
        view.updateNow()
        let page = try XCTUnwrap(view.firstScroll())
        var strip: Element?
        view.tree.forEachDescendant { if $0.kind == .hscroll { strip = $0 } }
        return (view, page, try XCTUnwrap(strip))
    }

    func wheel(dy: Int32 = 0, dx: Int32 = 0, lines: Bool = false, phase: NSEvent.Phase = [], momentum: NSEvent.Phase = []) -> NSEvent {
        let scrollPhase: [(NSEvent.Phase, Int64)] = [(.began, 1), (.changed, 2), (.ended, 4), (.cancelled, 8), (.mayBegin, 128)]
        let momentumPhase: [(NSEvent.Phase, Int64)] = [(.began, 1), (.changed, 2), (.ended, 3)]
        let event = LoomUITests.wheel(dy: dy, dx: dx, phase: scrollPhase.first { phase.contains($0.0) }?.1 ?? 0, momentum: momentumPhase.first { momentum.contains($0.0) }?.1 ?? 0, lines: lines)
        XCTAssertEqual(event.phase, phase)
        XCTAssertEqual(event.momentumPhase, momentum)
        return event
    }

    let onStrip = CGPoint(x: 150, y: 330)
    let offStrip = CGPoint(x: 150, y: 200)

    func testWheelMovesHoverBetweenTilesUnderAStationaryPointer() throws {
        hold(LoomMacPageView.primaryButtonDown, { false }) { LoomMacPageView.primaryButtonDown = $0 }
        let view = try rendered("""
        state events = ""
        ScrollView(.horizontal) {
            for i in range(6) key i {
                Rect().frame(width: 80, height: 80)
                    .onHover {
                        events += hovering ? "+\\(i)" : "-\\(i)"
                        if !hovering { emit("left") }
                    }
            }
        }
        """, width: 160, height: 80)
        let point = CGPoint(x: 40, y: 40)
        let move = try XCTUnwrap(NSEvent.mouseEvent(with: .mouseMoved, location: view.convert(point, to: nil),
            modifierFlags: [], timestamp: 1, windowNumber: 0, context: nil, eventNumber: 1, clickCount: 0, pressure: 0))
        view.mouseMoved(with: move)
        XCTAssertEqual(view.runtime.value(of: "events"), .string("+0"))
        view.scrollWheel(with: wheel(dy: -80), at: point)
        XCTAssertEqual(view.runtime.value(of: "events"), .string("+0-0+1"))
        view.scrollWheel(with: wheel(dy: -10), at: point)
        XCTAssertEqual(view.runtime.value(of: "events"), .string("+0-0+1"))

        let next = wheel(dy: -80)
        view.onEmit = { [weak view] name, _ in
            guard name == "left" else { return }
            view?.onEmit = nil
            view?.scrollWheel(with: next, at: point)
        }
        view.scrollWheel(with: next, at: point)
        XCTAssertEqual(view.runtime.value(of: "events"), .string("+0-0+1-1+3"))

        LoomMacPageView.primaryButtonDown = { true }
        view.scrollWheel(with: next, at: point)
        XCTAssertEqual(view.runtime.value(of: "events"), .string("+0-0+1-1+3"))
    }

    func testWheelMovesTheHighlightBetweenTilesUnderAStationaryPointer() throws {
        hold(LoomMacPageView.primaryButtonDown, { false }) { LoomMacPageView.primaryButtonDown = $0 }
        let view = try rendered("""
        ScrollView(.horizontal) {
            for i in range(6) key i { Rect().frame(width: 80, height: 80).hoverColor(.accent).id("t\\(i)") }
        }
        """, width: 160, height: 80)
        let point = CGPoint(x: 40, y: 40)
        let move = try XCTUnwrap(NSEvent.mouseEvent(with: .mouseMoved, location: view.convert(point, to: nil),
            modifierFlags: [], timestamp: 1, windowNumber: 0, context: nil, eventNumber: 1, clickCount: 0, pressure: 0))
        view.mouseMoved(with: move)
        func fill(_ id: String) -> CGColor? { (view.attachmentLayer(id: id))?.backgroundColor }
        let highlight = try XCTUnwrap(fill("t0"))
        view.scrollWheel(with: wheel(dy: -80), at: point)
        XCTAssertNotEqual(fill("t0"), highlight)
        XCTAssertEqual(fill("t1"), highlight)
    }

    func testScrollingUnderAStationaryPointerMovesTheHoverToTheRowThatArrives() throws {
        hold(LoomMacPageView.primaryButtonDown, { false }) { LoomMacPageView.primaryButtonDown = $0 }
        let view = try rendered("""
        state events = ""
        ScrollView {
            List(spacing: 0) {
                for i in range(60) key i {
                    Rect().frame(height: 40).fillWidth().hoverColor(.accent).onHover { events += hovering ? "+\\(i)" : "-\\(i)" }.id("r\\(i)")
                }
            }
        }
        """, width: 200, height: 400)
        let point = CGPoint(x: 40, y: 100)
        let move = try XCTUnwrap(NSEvent.mouseEvent(with: .mouseMoved, location: view.convert(point, to: nil),
            modifierFlags: [], timestamp: 1, windowNumber: 0, context: nil, eventNumber: 1, clickCount: 0, pressure: 0))
        view.mouseMoved(with: move)
        XCTAssertEqual(view.runtime.value(of: "events"), .string("+2"))
        func fill(_ id: String) -> CGColor? { (view.attachmentLayer(id: id))?.backgroundColor }
        let highlight = try XCTUnwrap(fill("r2"))
        view.scrollWheel(with: wheel(dy: -5, lines: true), at: point)
        XCTAssertEqual(view.firstScroll()?.scrollOffset.y, 120)
        XCTAssertEqual(view.runtime.value(of: "events"), .string("+2-2+5"))
        XCTAssertNotEqual(fill("r2"), highlight)
        XCTAssertEqual(fill("r5"), highlight)
        view.scrollWheel(with: wheel(phase: .began), at: point)
        view.scrollWheel(with: wheel(dy: -40, phase: .changed), at: point)
        XCTAssertEqual(view.runtime.value(of: "events"), .string("+2-2+5-5+6"))
        view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: 0, animated: false)
        XCTAssertEqual(view.runtime.value(of: "events"), .string("+2-2+5-5+6"), "a scroll from the document leaves the hover to the pointer")
    }

    func testHorizontalDeltasMoveTheStripAndVerticalWinsWhenBothAreSet() throws {
        let (view, _, strip) = try make()
        view.scrollWheel(with: wheel(dx: -30), at: onStrip)
        XCTAssertEqual(strip.scrollOffset.x, 30)
        view.scrollWheel(with: wheel(dy: -10, dx: 50), at: onStrip)
        XCTAssertEqual(strip.scrollOffset.x, 40)
    }

    func testOutsideTheStripTheListScrolls() throws {
        let (view, page, strip) = try make()
        view.scrollWheel(with: wheel(dy: -40), at: offStrip)
        XCTAssertEqual(page.scrollOffset.y, 40)
        XCTAssertEqual(strip.scrollOffset.x, 0)
    }

    func testAStripThatFitsPassesTheWheelToTheList() throws {
        let (view, page, strip) = try make(count: 2)
        view.scrollWheel(with: wheel(dy: -40), at: onStrip)
        XCTAssertEqual(strip.scrollOffset.x, 0)
        XCTAssertEqual(page.scrollOffset.y, 40)
    }

    func testLineDeltasUseLoomsLineStep() throws {
        let (view, _, strip) = try make()
        view.scrollWheel(with: wheel(dy: -2, lines: true), at: onStrip)
        XCTAssertEqual(strip.scrollOffset.x, 24)
    }

    func testAGestureStaysWithTheViewItBeganOver() throws {
        let (view, page, strip) = try make()
        view.scrollWheel(with: wheel(dy: -10, phase: .began), at: offStrip)
        view.scrollWheel(with: wheel(dy: -10, phase: .changed), at: onStrip)
        view.scrollWheel(with: wheel(dy: -10, momentum: .changed), at: onStrip)
        XCTAssertEqual(page.scrollOffset.y, 20, "the page decides its own fling and ignores the system momentum")
        XCTAssertEqual(strip.scrollOffset.x, 0)
        view.scrollWheel(with: wheel(momentum: .ended), at: onStrip)
        view.scrollWheel(with: wheel(dy: -10, phase: .began), at: onStrip)
        view.scrollWheel(with: wheel(dy: -10, phase: .changed), at: offStrip)
        view.scrollWheel(with: wheel(dy: -10, phase: .ended), at: offStrip)
        view.scrollWheel(with: wheel(dy: -5, momentum: .began), at: offStrip)
        view.scrollWheel(with: wheel(dy: -5, momentum: .changed), at: offStrip)
        view.scrollWheel(with: wheel(momentum: .ended), at: offStrip)
        XCTAssertEqual(strip.scrollOffset.x, 40)
        XCTAssertEqual(page.scrollOffset.y, 20)
        view.scrollWheel(with: wheel(dy: -10), at: offStrip)
        XCTAssertEqual(page.scrollOffset.y, 30, "mouse wheels route per event")
    }

    func testNoIndicatorAndNoScrollCallbackForTheStrip() throws {
        let (view, page, strip) = try make()
        XCTAssertTrue(page.style.scrollIndicators && page.maxScrollOffset > 0)
        XCTAssertFalse(strip.kind == .scroll && strip.style.scrollIndicators)
        var reported: [CGFloat] = []
        view.followPageScroll { reported.append($0.scrollOffset.y) }
        view.scrollWheel(with: wheel(dy: -40), at: onStrip)
        XCTAssertEqual(strip.scrollOffset.x, 40)
        XCTAssertTrue(reported.isEmpty, "hosts read onScroll as the page offset")
        var layers = [view.content]
        while let layer = layers.popLast() {
            if layer.bounds.height == 4 { XCTAssertEqual(layer.opacity, 0) }
            layers += layer.sublayers ?? []
        }
    }

    func testAccessibilityRevealScrollsTheStripThenTheList() throws {
        let (view, page, strip) = try make()
        let cards = strip.layoutChildren.filter { $0.kind == .rect }
        XCTAssertTrue(view.reveal(id: cards[9].style.id))
        XCTAssertEqual(strip.scrollOffset.x, 605, "the card's trailing edge comes into view, as for rows")
        XCTAssertEqual(page.scrollOffset.y, 0, "the strip is already inside the list's viewport")
        view.scrollWheel(with: wheel(dx: 605), at: onStrip)
        view.scroll(page, by: 374)
        XCTAssertTrue(view.reveal(id: cards[1].style.id))
        XCTAssertEqual(strip.scrollOffset.x, 0)
        XCTAssertEqual(page.scrollOffset.y, 300, "then the list scrolls the strip's top into view")
    }

    func testTapsLandOnTheScrolledCard() throws {
        let (view, _, strip) = try make()
        view.scrollWheel(with: wheel(dx: -200), at: onStrip)
        XCTAssertEqual(strip.scrollOffset.x, 200)
        XCTAssertEqual(view.interactiveRegion(at: onStrip)?.id, "t3", "x 150 + 200 = 350 lies in t3 (275…365)")
    }
}

final class CornerCurveTests: XCTestCase {
    func testContinuousCornersFollowTheStyleAndResetWhenDropped() throws {
        let source = """
        state smooth = true
        VStack { ZStack { Text("x") }.frame(width: 80, height: 55).background(.card).cornerRadius(10, curve: smooth ? "continuous" : "circular").border(.separator, 1).id("card") }
        """
        let view = try rendered(source, width: 200, height: 100)
        var card: Element?
        view.tree.forEachDescendant { if $0.style.id == "card" { card = $0 } }
        let layer = try XCTUnwrap(card?.renderObject as? CALayer)
        XCTAssertEqual(layer.cornerCurve, .continuous)
        XCTAssertEqual(layer.cornerRadius, 10)
        view.runtime.set("smooth", .bool(false))
        view.updateNow()
        XCTAssertEqual((card?.renderObject as? CALayer)?.cornerCurve, .circular)
        XCTAssertThrowsError(try LoomCompiler.compile("Rect().cornerRadius(10, bend: 2)"))
    }
}
