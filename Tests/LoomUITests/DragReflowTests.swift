import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

@MainActor final class DragReflowTests: LoomUITestCase {
    private func makeView(anchor: String) throws -> LoomMacPageView {
        let view = openPage(document: try LoomCompiler.compile("""
        state side = 300
        state base = 300
        state items = []
        HStack(spacing: 0) {
            ScrollView(anchor: "\(anchor)") {
                List(spacing: 0) {
                    for item in items key item.id {
                        VStack(spacing: 3) {
                            Text(item.text).font(size: 13).fillWidth()
                            if item.id % 3 == 0 { Rect().fill(.accent).fillWidth().aspect(1.37) }
                        }.fillWidth().padding(8).id("item\\(item.id)")
                    }
                }
            }.frame(width: side).fillHeight().id("list")
            Rect().fill(.separator).frame(width: 6).fillHeight().onDrag { if began { base = side }; side = clamp(base + dx, 120, 500) }.id("divider")
            Rect().grow().fillHeight()
        }.fillWidth().fillHeight()
        """), initialState: ["items": .list((0 ..< 200).map { i in
            .record(["id": .int(i), "text": .string("Row \(i) " + String(repeating: "wraps in a narrow list ", count: 1 + i % 7))])
        })], frame: NSRect(x: 0, y: 0, width: 700, height: 480))
        windows.append(makeWindow(view, style: [.titled]))
        view.updateNow()
        return view
    }

    private func list(_ view: LoomMacPageView) throws -> (scroll: Element, rows: [Element]) {
        (try XCTUnwrap(view.element(id: "list")), view.elements(where: { $0.style.id.hasPrefix("item") }))
    }

    private func visibleRows(_ view: LoomMacPageView) throws -> [Int: CGRect] {
        let (scroll, rows) = try list(view)
        var shown: [Int: CGRect] = [:]
        for row in rows where row.frame.intersects(scroll.frame) {
            let i = try XCTUnwrap(Int(row.style.id.dropFirst(4)))
            shown[i] = row.frame.offsetBy(dx: -scroll.frame.minX, dy: -scroll.frame.minY)
        }
        return shown
    }

    private func assertSameRows(_ a: LoomMacPageView, _ b: LoomMacPageView, _ message: String) throws {
        let x = try visibleRows(a), y = try visibleRows(b)
        XCTAssertFalse(x.isEmpty, message)
        XCTAssertEqual(Set(x.keys), Set(y.keys), message)
        for (i, frame) in x {
            guard let other = y[i] else { continue }
            XCTAssertEqual(frame.minY, other.minY, accuracy: 0.001, "\(message) row \(i)")
            XCTAssertEqual(frame.height, other.height, accuracy: 0.001, "\(message) row \(i)")
            XCTAssertEqual(frame.width, other.width, accuracy: 0.001, "\(message) row \(i)")
        }
    }

    private func pair(anchor: String) throws -> (dragged: LoomMacPageView, plain: LoomMacPageView) {
        let pair = (dragged: try makeView(anchor: anchor), plain: try makeView(anchor: anchor))
        for view in [pair.dragged, pair.plain] {
            let scroll = try list(view).scroll
            for _ in 0 ..< 10 { view.scroll(scroll, by: anchor == "bottom" ? -200 : 200) }
        }
        try assertSameRows(pair.dragged, pair.plain, "before the drag")
        return pair
    }

    private func widen(_ view: LoomMacPageView, to side: Int) {
        view.runtime.set("side", .int(side))
        view.updateNow()
    }

    private func checkDrag(anchor: String) throws {
        let (dragged, plain) = try pair(anchor: anchor)
        let start = CGPoint(x: 303, y: 200)
        dragged.mouseDown(with: event(dragged, .leftMouseDown, start))
        var deferred = false
        let before = (dragged: dragged.text.layouts, plain: plain.text.layouts)
        for side in [320, 380, 460, 400, 300, 220, 120, 500, 480, 120, 330] {
            dragged.mouseDragged(with: event(dragged, .leftMouseDragged, CGPoint(x: start.x + CGFloat(side - 300), y: 200)))
            dragged.updateNow()
            XCTAssertEqual(dragged.runtime.value(of: "side")?.asInt, side)
            widen(plain, to: side)
            let state = try list(dragged)
            deferred = deferred || state.rows.contains { !$0.frame.intersects(state.scroll.frame) && $0.frame.width != CGFloat(side) }
            try assertSameRows(dragged, plain, "\(anchor) at \(side)")
        }
        XCTAssertTrue(deferred, "rows outside the viewport wait for the end of the drag")
        XCTAssertLessThan(dragged.text.layouts - before.dragged, (plain.text.layouts - before.plain) * 3 / 4)
        dragged.mouseUp(with: event(dragged, .leftMouseUp, CGPoint(x: start.x + 30, y: 200)))
        dragged.updateNow()
        XCTAssertNil(dragged.windowPress)
        try assertSameRows(dragged, plain, "\(anchor) after the drag")
        for row in try list(dragged).rows { XCTAssertEqual(row.frame.width, 330) }
    }

    func testDividerDragKeepsVisibleRowsExactInATopList() throws { try checkDrag(anchor: "top") }

    func testDividerDragKeepsVisibleRowsExactInABottomList() throws { try checkDrag(anchor: "bottom") }

    func testScrollDuringADividerDragShowsRowsAtTheNewWidth() throws {
        let (dragged, plain) = try pair(anchor: "top")
        dragged.mouseDown(with: event(dragged, .leftMouseDown, CGPoint(x: 303, y: 200)))
        dragged.mouseDragged(with: event(dragged, .leftMouseDragged, CGPoint(x: 183, y: 200)))
        widen(plain, to: 180)
        XCTAssertTrue(try list(dragged).rows.contains { $0.frame.width == 300 })
        for view in [dragged, plain] { view.scroll(try list(view).scroll, by: 400) }
        XCTAssertTrue(try list(dragged).rows.allSatisfy { $0.frame.width == 180 })
        try assertSameRows(dragged, plain, "after a scroll")
    }

    func testCancelledDividerDragSettlesEveryRow() throws {
        let (dragged, _) = try pair(anchor: "top")
        dragged.mouseDown(with: event(dragged, .leftMouseDown, CGPoint(x: 303, y: 200)))
        dragged.mouseDragged(with: event(dragged, .leftMouseDragged, CGPoint(x: 183, y: 200)))
        XCTAssertTrue(try list(dragged).rows.contains { $0.frame.width == 300 })
        dragged.openingPressDidFinish(at: nil)
        XCTAssertTrue(try list(dragged).rows.allSatisfy { $0.frame.width == 180 })
        for row in try list(dragged).rows { XCTAssertEqual(row.frame.width, 180) }
    }
}
