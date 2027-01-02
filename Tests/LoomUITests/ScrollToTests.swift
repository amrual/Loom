import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class ScrollToTests: XCTestCase {

    let chat = """
    import scroll
    state rows = map(range(300), i => ["id": i + 1])
    VStack(spacing: 0) {
        ScrollView(anchor: .bottom) {
            List { for r in rows key r.id { Text("Row \\(r.id)").frame(height: 30).fillWidth().id("r-\\(r.id)") } }
        }.grow().id("s")
    }
    on add() { rows.append(["id": count(rows) + 1]); scroll.to("s", "bottom", false) }
    on top() { scroll.to("s", "top", false) }
    on row(id, anchor) { scroll.to("r-\\(id)", anchor, false) }
    on offset(y) { scroll.toOffset("s", y, false) }
    on shifted(id, shift) { scroll.to("r-\\(id)", "top", false, shift) }
    on by(delta) { scroll.by("s", delta, false) }
    """

    func testScrollToEdgesAndAppendedRow() throws {
        let view = try make(chat)
        let scroll = try XCTUnwrap(view.element(id: "s"))
        view.scroll(scroll, toOffset: 1000, animated: false)
        XCTAssertFalse(scroll.sticksToBottom)
        view.handle("add")
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, scroll.maxScrollOffset)
        XCTAssertTrue(scroll.sticksToBottom)
        XCTAssertNotNil(view.element(id: "r-301"))
        view.handle("top")
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, 0)
        view.handle("offset", [.int(450)])
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, 450)
    }

    func testScrollToARowRestsInsideTheContentInsets() throws {
        let view = try make(chat.replacingOccurrences(of: ".grow().id(\"s\")", with: ".contentInsets(top: 100, bottom: 50).grow().id(\"s\")"))
        let scroll = try XCTUnwrap(view.element(id: "s"))
        view.handle("row", [.int(50), .string("top")])
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, 49 * 30)
        view.handle("row", [.int(100), .string("bottom")])
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, 100 + 100 * 30 + 50 - scroll.frame.height)
        view.handle("row", [.int(150), .string("center")])
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, 149 * 30 - (scroll.frame.height - 150 - 30) / 2)
    }

    func testScrollToAnUnrealisedRowWithAnchors() throws {
        let view = try make(chat)
        let scroll = try XCTUnwrap(view.element(id: "s"))
        XCTAssertNil(view.element(id: "r-5"))
        view.handle("row", [.int(5), .string("top")])
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, 120)
        view.handle("row", [.int(100), .string("center")])
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, 99 * 30 - (scroll.frame.height - 30) / 2)
        view.handle("row", [.int(150), .string("bottom")])
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, 150 * 30 - scroll.frame.height)
        let before = scroll.scrollOffset.y
        view.handle("row", [.int(148), .string("")])
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, before, "nearest leaves a visible row in place")
    }

    func testScrollToARowRealisedForTheScrollKeepsThatRow() throws {
        let view = try make("""
        import scroll
        state rows = [["id": 1, "h": 2600], ["id": 28, "h": 400]]
        ScrollView {
            List(spacing: 0) { for r in rows key r.id { Rect().frame(height: r.h).fillWidth().id("r-\\(r.id)") } }
        }.fillWidth().fillHeight().id("s")
        on row(id) { scroll.to("r-\\(id)", "top", false) }
        on replace() { rows = [["id": 2, "h": 2600], ["id": 29, "h": 400]] }
        on grow() { rows = map(range(300), i => ["id": i + 100, "h": 40]) }
        """)
        let scroll = try XCTUnwrap(view.element(id: "s"))
        XCTAssertNil(view.element(id: "r-28"))
        view.handle("row", [.int(28)])
        view.updateNow()
        XCTAssertNotNil(view.element(id: "r-28"))
        XCTAssertEqual(scroll.scrollOffset.y, scroll.maxScrollOffset)
        view.handle("replace")
        view.handle("row", [.int(2)])
        view.updateNow()
        XCTAssertNotNil(view.element(id: "r-2"))
        XCTAssertEqual(scroll.scrollOffset.y, 0)
        view.handle("grow")
        view.handle("row", [.int(250)])
        view.updateNow()
        let shown = try XCTUnwrap(view.element(id: "r-250"))
        XCTAssertEqual(view.absoluteFrame(shown).minY, view.absoluteFrame(scroll).minY)
        XCTAssertLessThan(view.runtime.lazyForEaches.reduce(0) { $0 + $1.children.count }, 80)
    }

    func testScrollToRowWithOffsetAndScrollByAreClamped() throws {
        let view = try make(chat)
        let scroll = try XCTUnwrap(view.element(id: "s"))
        XCTAssertNil(view.element(id: "r-50"))
        view.handle("shifted", [.int(50), .int(-10)])
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, 49 * 30 - 10)
        view.handle("shifted", [.int(1), .int(-10)])
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, 0)
        view.handle("by", [.int(75)])
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, 75)
        view.handle("by", [.int(-50)])
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, 25)
        view.handle("by", [.int(100000)])
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, scroll.maxScrollOffset)
    }

    func testScrollToUnknownIdDoesNothing() throws {
        let view = try make(chat)
        let scroll = try XCTUnwrap(view.element(id: "s"))
        let before = scroll.scrollOffset.y
        view.handle("row", [.int(9999), .string("top")])
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, before)
    }

    func testHorizontalScrollActionsRespectAnimation() throws {
        let view = try make("""
        import scroll
        ScrollView(.horizontal) {
            HList { for i in range(12) key i { Text("Card").frame(width: 90, height: 74).id("card-\\(i)") } }
        }.id("strip")
        on center() { scroll.to("card-4", "center") }
        on offset(animated) { scroll.toOffset("strip", 120, animated) }
        """, width: 300, height: 90)
        let strip = try XCTUnwrap(view.element(id: "strip"))

        view.handle("center")
        view.updateNow()
        XCTAssertEqual(strip.scrollOffset.x, 255)
        let card = try XCTUnwrap(view.attachmentLayers(id: "card-4").first)
        let content = try XCTUnwrap(sequence(first: card) { $0.superlayer }.first { $0.animation(forKey: LoomRevealMotion.key) != nil })
        let first = content.animation(forKey: LoomRevealMotion.key) as? CABasicAnimation
        XCTAssertEqual(first?.fromValue as? CGFloat, 0)
        XCTAssertEqual(first?.toValue as? CGFloat, -255)

        view.handle("offset", [.bool(false)])
        view.updateNow()
        XCTAssertEqual(strip.scrollOffset.x, 120)
        XCTAssertNil(content.animation(forKey: LoomRevealMotion.key))

        view.handle("center")
        view.updateNow()
        view.handle("offset", [.bool(true)])
        view.updateNow()
        XCTAssertEqual(strip.scrollOffset.x, 120)
        let last = content.animation(forKey: LoomRevealMotion.key) as? CABasicAnimation
        XCTAssertEqual(last?.toValue as? CGFloat, -120)
    }

    func testScrollToAViewInALoopInsideARowThatIsNotCreated() throws {
        let view = try make("""
        import scroll
        state days = map(range(80), d => ["id": d, "messages": map(range(5), m => ["id": d * 5 + m])])
        ScrollView {
            List(spacing: 0) {
                for day in days key day.id {
                    VStack(spacing: 0) {
                        Text("Day \\(day.id)").frame(height: 20).fillWidth()
                        for m in day.messages key m.id { Rect().frame(height: 40).fillWidth().id("m-\\(m.id)") }
                    }
                }
            }
        }.fillWidth().fillHeight().id("s")
        on show(id) { scroll.to("m-\\(id)", "top", false) }
        """)
        let scroll = try XCTUnwrap(view.element(id: "s"))
        XCTAssertNil(view.element(id: "m-302"))
        view.handle("show", [.int(302)])
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, 60 * 220 + 20 + 2 * 40)
        XCTAssertEqual(view.element(id: "m-302").map { view.absoluteFrame($0).minY }, view.absoluteFrame(scroll).minY)
    }

    func testScrollToATileOfAStripInARowThatIsNotCreated() throws {
        let view = try make("""
        import scroll
        state shelves = map(range(80), s => ["id": s, "books": map(range(60), b => ["id": s * 100 + b])])
        ScrollView {
            List(spacing: 0) {
                for shelf in shelves key shelf.id {
                    ScrollView(.horizontal) {
                        List(.horizontal, spacing: 0) { for b in shelf.books key b.id { Rect().frame(width: 60, height: 40).id("b-\\(b.id)") } }
                    }.frame(height: 40).fillWidth().id("shelf-\\(shelf.id)")
                }
            }
        }.fillWidth().fillHeight().id("s")
        on show(id) { scroll.to("b-\\(id)", "leading", false) }
        """)
        view.handle("show", [.int(7030)])
        view.updateNow()
        XCTAssertEqual(view.element(id: "shelf-70")?.scrollOffset.x, 30 * 60)
        XCTAssertNotNil(view.element(id: "b-7030"))
    }

    func testScrollToAViewThatNoRowShowsCreatesOnlyOneRow() throws {
        let view = try make("""
        import scroll
        ScrollView {
            List(spacing: 0) {
                for row in range(400) key row {
                    ViewThatFits {
                        Rect().frame(height: 40).fillWidth()
                        Rect().frame(height: 40).fillWidth().id("spare")
                    }
                }
            }
        }.fillWidth().fillHeight()
        on show() { scroll.to("spare", "top", false) }
        """)
        let rows = try XCTUnwrap(view.runtime.lazyForEaches.first)
        let created = rows.children.count
        view.handle("show")
        view.updateNow()
        XCTAssertEqual(rows.children.count, created + 1)
    }
}
