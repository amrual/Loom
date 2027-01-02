import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class StripWheelTests: XCTestCase {
    private static let source = """
    ScrollView {
        VStack(spacing: 0) {
            Rect().frame(height: 300).fillWidth()
            ScrollView(.horizontal, wheel: "horizontal") {
                for i in range(12) key i { Rect().frame(width: 90, height: 74).background(.card).id("t\\(i)") }
            }.id("strip")
            Rect().frame(height: 400).fillWidth()
        }
    }
    """

    private let onStrip = CGPoint(x: 150, y: 330)

    private func make() throws -> (LoomMacPageView, Element, Element) {
        let view = try rendered(StripWheelTests.source, width: 300, height: 400)
        let page = try XCTUnwrap(view.firstScroll())
        return (view, page, try XCTUnwrap(view.element(id: "strip")))
    }

    func testAVerticalGestureOverTheStripScrollsTheListAndAHorizontalOneTheStrip() throws {
        let (view, page, strip) = try make()
        XCTAssertTrue(strip.style.stripWheel)
        view.scrollWheel(with: wheel(dy: -40), at: onStrip)
        XCTAssertEqual(strip.scrollOffset.x, 0)
        XCTAssertEqual(page.scrollOffset.y, 40)
        view.scrollWheel(with: wheel(dx: -30), at: onStrip)
        XCTAssertEqual(strip.scrollOffset.x, 30)
        XCTAssertEqual(page.scrollOffset.y, 40)
        view.scrollWheel(with: wheel(dy: -10, dx: -50), at: onStrip)
        XCTAssertEqual(strip.scrollOffset.x, 80)
    }

    func testScrollObserversSeeStripScrollsOnlyWhenTheyAskForThem() throws {
        let (view, _, strip) = try make()
        var plain: [String] = []
        var strips: [CGFloat] = []
        view.followPageScroll { _ in plain.append("page") }
        view.followScrolls { strips.append(view.element(id: "strip")?.scrollOffset.x ?? .nan) }
        view.scroll(strip, by: 50)
        XCTAssertEqual(plain, [])
        XCTAssertEqual(strips, [50])
        view.scroll(try XCTUnwrap(view.firstScroll()), by: 20)
        XCTAssertEqual(plain.count, 1)
        XCTAssertEqual(strips, [50, 50])
    }

    func testMomentumWithoutALatchStillHonoursTheStripRule() throws {
        let (view, page, strip) = try make()
        view.scrollWheel(with: wheel(dy: -20, momentum: 2), at: onStrip)
        XCTAssertEqual(strip.scrollOffset.x, 0)
        XCTAssertEqual(page.scrollOffset.y, 0, "the page decides its own fling and ignores the system momentum")
    }

    func testAGestureThatTurnsVerticalHandsTheBufferedBeginToTheList() throws {
        let (view, page, strip) = try make()
        view.scrollWheel(with: wheel(phase: 128), at: onStrip)
        view.scrollWheel(with: wheel(phase: 1), at: onStrip)
        XCTAssertEqual(page.scrollOffset.y, 0)
        view.scrollWheel(with: wheel(dy: -20, phase: 2), at: onStrip)
        XCTAssertEqual(strip.scrollOffset.x, 0)
        XCTAssertEqual(page.scrollOffset.y, 20)
    }

    func testAnElasticStripHoldsItsLeadingEdgeWhileFingersRest() throws {
        let elastic = Self.source.replacingOccurrences(of: "}.id(\"strip\")", with: "}.id(\"strip\").elastic(\"leading\")")
        let view = try rendered(elastic, width: 300, height: 400)
        let first = try XCTUnwrap(view.pageRect(id: "t0"))
        view.scrollWheel(with: wheel(dx: 80, phase: 1), at: onStrip)
        view.scrollWheel(with: wheel(dx: 80, phase: 2), at: onStrip)
        let pulled = try XCTUnwrap(view.pageRect(id: "t0"))
        XCTAssertGreaterThan(pulled.minX, first.minX)
        for height in [410, 400] {
            view.setFrameSize(CGSize(width: 300, height: height))
            view.updateNow()
            XCTAssertTrue(view.fingersRest)
            XCTAssertEqual(try XCTUnwrap(view.pageRect(id: "t0")).minX, pulled.minX)
        }
        view.scrollWheel(with: wheel(phase: 4), at: onStrip)
        XCTAssertFalse(view.fingersRest)
    }

    func testAnElasticStripStretchesUnderTheFingersAndComesBack() throws {
        let elastic = StripWheelTests.source.replacingOccurrences(of: "}.id(\"strip\")", with: "}.id(\"strip\").elastic(\"leading\")")
        let view = try rendered(elastic, width: 300, height: 400)
        let strip = try XCTUnwrap(view.element(id: "strip")), last = strip.contentSize.width - strip.frame.width
        view.scrollWheel(with: wheel(dx: -30, phase: 1), at: onStrip)
        XCTAssertEqual(strip.scrollOffset.x, 30)
        view.scrollWheel(with: wheel(dx: 30, phase: 2), at: onStrip)
        for _ in 0 ..< 4 { view.scrollWheel(with: wheel(dx: 100, phase: 2), at: onStrip) }
        let stretched = strip.scrollOffset.x
        XCTAssertLessThan(stretched, -5)
        strip.invalidateLayout()
        view.updateNow()
        XCTAssertEqual(strip.scrollOffset.x, stretched)
        view.scrollWheel(with: wheel(phase: 4), at: onStrip)
        XCTAssertLessThan(strip.scrollOffset.x, 0)
        view.scroll(strip, by: 0)
        XCTAssertEqual(strip.scrollOffset.x, 0)
        view.scroll(strip, by: last)
        view.scrollWheel(with: wheel(dx: -80, phase: 1), at: onStrip)
        XCTAssertEqual(strip.scrollOffset.x, last)
        view.scrollElasticity = .none
        view.scroll(strip, by: -last)
        view.scrollWheel(with: wheel(dx: 80, phase: 1), at: onStrip)
        XCTAssertEqual(strip.scrollOffset.x, 0)
    }
}
