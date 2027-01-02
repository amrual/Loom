import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class OutdatedRowsTests: XCTestCase {
    private func make(_ extra: String = "", modifier: String = "", text: String = "\\(query) \\(n)", count: Int = 400) throws -> (view: LoomMacPageView, window: NSWindow, scroll: Element, list: Element) {
        let source = """
        state query = "a"
        state other = 0
        state on = false
        state name = ""
        ScrollView {
            List(spacing: 0) {
                for n in range(\(count)) key n {
                    HStack { Text("\(text)"); \(extra) }.frame(height: 30 + n % 3 * 7).fillWidth()\(modifier).id("row\\(n)")
                }
            }.padding(top: 12)
        }
        """
        let view = try openPage(source, width: 300, height: 400)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        let scroll = try XCTUnwrap(view.firstScroll())
        for _ in 0..<6 {
            view.scroll(scroll, by: 260)
        }
        return (view, window, scroll, try XCTUnwrap(view.runtime.lazyForEaches.first))
    }

    private func far(_ list: Element, _ scroll: Element, _ view: LoomMacPageView) -> Set<Int> {
        let height = scroll.frame.height, top = scroll.scrollOffset.y - 12
        return Set(rows(list).keys.filter {
            let y = list.rowOffsets[$0]
            return y + list.rowHeightList[$0] <= top - height * 1.5 || y >= top + height * (1 + 1.5)
        })
    }

    func testOutdatedTextFarFromTheViewportIsReleased() throws {
        let (view, window, scroll, list) = try make()
        defer { window.close() }
        let before = rows(list), away = far(list, scroll, view), offset = scroll.scrollOffset.y, height = list.rowOffsets.last
        XCTAssertGreaterThanOrEqual(away.count, 8)
        view.runtime.set("query", .string("b"))
        view.updateNow()
        let after = rows(list)
        XCTAssertTrue(away.isDisjoint(with: after.keys))
        for (index, row) in before where !away.contains(index) { XCTAssertTrue(after[index] === row, "row \(index)") }
        XCTAssertEqual(scroll.scrollOffset.y, offset)
        XCTAssertEqual(list.rowOffsets.last, height)
    }

    func testReleasedRowsReturnWithTheNewText() throws {
        let (view, window, scroll, list) = try make()
        defer { window.close() }
        let index = try XCTUnwrap(far(list, scroll, view).min())
        view.runtime.set("query", .string("b"))
        view.updateNow()
        XCTAssertNil(rows(list)[index])
        view.scroll(scroll, by: list.rowOffsets[index] - scroll.scrollOffset.y)
        let text = try XCTUnwrap(rows(list)[index]?.layoutChildren.first?.children.first)
        XCTAssertEqual(text.style.text, "b \(index)")
        XCTAssertEqual((text.textLayout as? TextBox)?.string as String?, "b \(index)")
    }

    func testRowsWithUnchangedTextStay() throws {
        let (view, window, scroll, list) = try make("Rect().frame(width: 10 + other, height: 10)", text: "row \\(n)")
        defer { window.close() }
        let away = far(list, scroll, view)
        XCTAssertGreaterThanOrEqual(away.count, 8)
        view.runtime.set("other", .int(4))
        view.updateNow()
        XCTAssertTrue(away.isSubset(of: rows(list).keys))
    }

    func testRowsThatHoldAControlOrHandleAppearanceStay() throws {
        for (extra, modifier) in [("Toggle(isOn: $on)", ""), ("TextField(\"name\", text: $name)", ""), ("", ".onDisappear { other = 2 }")] {
            let (view, window, scroll, list) = try make(extra, modifier: modifier)
            defer { window.close() }
            let away = far(list, scroll, view)
            XCTAssertGreaterThanOrEqual(away.count, 8)
            view.runtime.set("query", .string("b"))
            view.updateNow()
            XCTAssertTrue(away.isSubset(of: rows(list).keys), extra + modifier)
        }
    }

    func testAForcedUpdateKeepsEveryRow() throws {
        let (view, window, scroll, list) = try make()
        defer { window.close() }
        let away = far(list, scroll, view)
        view.runtime.set("query", .string("b"))
        view.session.dirty = true
        view.updateNow()
        XCTAssertTrue(away.isSubset(of: rows(list).keys))
    }
}
