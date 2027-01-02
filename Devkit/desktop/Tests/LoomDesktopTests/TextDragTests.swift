import CLoomHost
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore

final class TextDragTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 300, height: 400) }
    override var holdsClock: Bool { true }

    private func open(_ body: String, note: String = "one two three") throws -> Screen {
        try super.open("""
        state note = "\(note)"
        state other = "abc def"
        VStack { \(body) }
        """, held: true)
    }

    private func note(_ options: String = "", text: String = "one two three", selecting range: Range<Int> = 0..<4) throws -> (Screen, TypedField) {
        let screen = try open("TextField(\"Note\", text: $note)\(options).id(\"note\").fillWidth()", note: text)
        XCTAssertTrue(screen.focus(on: "note"))
        let field = try XCTUnwrap(screen.typing)
        field.select(range)
        screen.frame(size, scale: 1, time: 0)
        return (screen, field)
    }

    private func secret() throws -> (Screen, TypedField) { try note(".secure()") }

    private func place(_ screen: Screen, _ id: String, _ offset: Int) throws -> CGPoint {
        try searchPlace(screen, id, offset)
    }

    private func lift(_ screen: Screen, _ start: CGPoint, to end: CGPoint) {
        screen.down(start, button: 0, clicks: 1, modifiers: 0)
        screen.move(end, held: true)
    }

    private func drag(_ screen: Screen, _ start: CGPoint, to end: CGPoint) {
        lift(screen, start, to: end)
        screen.frame(size, scale: 1, time: 0)
        screen.up(end, button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: 0)
    }

    func testHeldTextLightsUpNoButtonThatMovesUnderIt() throws {
        let screen = try open("TextField(\"Note\", text: $note).id(\"note\"); if other != \"\" { Rect().frame(width: 300, height: 90) }; Rect().frame(width: 300, height: 250).hoverColor(.red).onTap {}")
        XCTAssertTrue(screen.focus(on: "note"))
        try XCTUnwrap(screen.typing).select(0..<4)
        screen.frame(size, scale: 1, time: 0)
        let end = CGPoint(x: 150, y: 110)
        lift(screen, try place(screen, "note", 1), to: end)
        screen.runtime.set("other", .string(""))
        for step in 1...3 { screen.frame(size, scale: 1, time: Double(step)) }
        XCTAssertNil(screen.highlighted)
        screen.up(end, button: 0, clicks: 1, modifiers: 0)
        XCTAssertNotNil(screen.highlighted)
    }

    func testTheHostGetsTheTextOfADragUntilItEnds() throws {
        let kept = RenderWindows.current, window = TestRenderWindow()
        defer { RenderWindows.current = kept }
        RenderWindows.current = window
        let (screen, field) = try note()
        let start = try place(screen, "note", 1), end = try place(screen, "note", 8)
        lift(screen, start, to: CGPoint(x: start.x + 1, y: start.y))
        XCTAssertEqual(window.offers, [])
        screen.move(end, held: true)
        screen.move(CGPoint(x: -1, y: -1), held: true)
        XCTAssertEqual(window.offers, ["one "])
        screen.settlePress()
        XCTAssertEqual(window.offers, ["one ", ""])
        XCTAssertEqual(field.edit.text, "one two three")
        XCTAssertEqual(field.edit.selection, 0..<4)
        drag(screen, start, to: end)
        XCTAssertEqual(window.offers, ["one ", "", "one ", ""])
        let (hidden, _) = try secret()
        drag(hidden, try place(hidden, "note", 1), to: try place(hidden, "note", 8))
        XCTAssertEqual(window.offers.count, 4)
    }
}
