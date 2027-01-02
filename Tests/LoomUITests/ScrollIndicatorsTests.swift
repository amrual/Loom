import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ScrollIndicatorsTests: VisibleWindowTestCase {
    private func make(_ modifier: String) throws -> LoomMacPageView {
        let source = """
        state count = 60
        state shown = true
        ScrollView {
            VStack(spacing: 0) {
                for i in range(count) { Text("Row \\(i)").frame(height: 40).fillWidth() }
            }
        }\(modifier).id("list")
        """
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 400))
        self.window = window
        let view = try openPage(source, width: 300, height: 400)
        window.contentView = view
        view.updateNow()
        return view
    }
    private func assertIndicator(_ view: LoomMacPageView, width: CGFloat?, file: StaticString = #filePath, line: UInt = #line) {
        view.updateNow()
        var layers = [view.layer].compactMap { $0 }, widths: [CGFloat] = []
        while let layer = layers.popLast() {
            if [3, 7, 14, 16].contains(layer.bounds.width), layer.bounds.height >= 24, layer.backgroundColor != nil {
                widths.append(layer.bounds.width)
            }
            layers += layer.sublayers ?? []
        }
        XCTAssertEqual(widths, width.map { [$0] } ?? [], file: file, line: line)
    }

    func testIndicatorsAreOnByDefault() throws {
        let view = try make("")
        let scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertTrue(scroll.style.scrollIndicators)
        assertIndicator(view, width: 3)
        XCTAssertGreaterThan(scroll.maxScrollOffset, 0)
        hoverPointer(view, CGPoint(x: 295, y: 50))
        assertIndicator(view, width: 7)
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: 295, y: 50)))
        view.mouseDragged(with: event(view, .leftMouseDragged, CGPoint(x: 295, y: 150)))
        view.updateNow()
        XCTAssertGreaterThan(scroll.scrollOffset.y, 0)
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 295, y: 150)))
    }

    func testAHiddenIndicatorIsNeitherDrawnNorHit() throws {
        let view = try make(".scrollIndicators(false)")
        let scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertFalse(scroll.style.scrollIndicators)
        assertIndicator(view, width: nil)
        hoverPointer(view, CGPoint(x: 295, y: 50))
        assertIndicator(view, width: nil)
        click(view, CGPoint(x: 295, y: 300))
        XCTAssertEqual(scroll.scrollOffset.y, 0)
        view.autoscroll(in: "list", with: event(view, .leftMouseDragged, CGPoint(x: 295, y: 420)))
        assertIndicator(view, width: nil)
        view.scroll(scroll, toOffset: 200, animated: false)
        assertIndicator(view, width: nil)
    }

    func testDraggingTheThumbReachesTheBottomAfterTheListGrows() throws {
        let view = try make(".anchor(.bottom)")
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, toOffset: scroll.maxScrollOffset / 2, animated: false)
        let x = view.bounds.maxX - 5
        let start = try XCTUnwrap(view.pageRect(id: "list"))
        view.mouseDown(with: event(view, .leftMouseDown, CGPoint(x: x, y: start.midY)))

        let oldMaximum = scroll.maxScrollOffset
        view.runtime.set("count", .int(120))
        view.updateNow()
        XCTAssertGreaterThan(scroll.maxScrollOffset, oldMaximum)

        var knobs = view.session.handle?.observe([.string("barKnobs"), .double(300), .double(400), .double(scroll.contentSize.height), .double(scroll.maxScrollOffset), .double(view.text.scale), .int(0), .int(0), .int(0), .int(0)])
        let end = try XCTUnwrap(knobs?.rect())
        view.mouseDragged(with: event(view, .leftMouseDragged, CGPoint(x: x, y: end.midY)))
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, scroll.maxScrollOffset, accuracy: 1)
        view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: x, y: end.midY)))
    }

    func testTheIndicatorFollowsAStateToggle() throws {
        let view = try make(".scrollIndicators(shown)")
        let scroll = try XCTUnwrap(view.firstScroll())
        assertIndicator(view, width: 3)
        hoverPointer(view, CGPoint(x: 295, y: 50))
        assertIndicator(view, width: 7)
        view.runtime.set("shown", .bool(false))
        view.updateNow()
        assertIndicator(view, width: nil)
        XCTAssertFalse(scroll.style.scrollIndicators)
        click(view, CGPoint(x: 295, y: 300))
        XCTAssertEqual(scroll.scrollOffset.y, 0)
        hoverPointer(view, CGPoint(x: 295, y: 50))
        assertIndicator(view, width: nil)
        view.runtime.set("shown", .bool(true))
        view.updateNow()
        assertIndicator(view, width: 3)
    }

    func testHitZoneRespectsScrollerInsetsAndWideSkin() throws {
        let saved = LoomScrollIndicator.style
        defer { LoomScrollIndicator.style = saved }
        LoomScrollIndicator.style = .init(width: 14, radius: 2, inset: 4, day: nil, night: nil, hoverWidth: 16)
        let view = try make("")
        view.setScrollInsets(top: 40, bottom: 50)
        view.updateNow()
        let scroll = try XCTUnwrap(view.firstScroll())
        hoverPointer(view, CGPoint(x: 295, y: 15))
        assertIndicator(view, width: 14)
        click(view, CGPoint(x: 295, y: 370))
        XCTAssertEqual(scroll.scrollOffset.y, 0)
        hoverPointer(view, CGPoint(x: 282, y: 100))
        assertIndicator(view, width: 16)
        click(view, CGPoint(x: 282, y: 100))
        XCTAssertGreaterThan(scroll.scrollOffset.y, 0)
    }
}
