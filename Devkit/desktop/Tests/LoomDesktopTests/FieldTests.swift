@testable import LoomDesktop
@_spi(LoomDesktop) @testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class FieldTests: DesktopTextTestCase {
    private func nameScreen(width: CGFloat = 300) throws -> Screen {
        try open(#"VStack { TextField("Name").id("name") }"#, size: CGSize(width: width, height: 100))
    }

    private func focusedField(_ screen: Screen, _ id: String, afterFocus: () -> Void = {}) throws -> TypedField {
        XCTAssertTrue(screen.focus(on: id))
        screen.frame(screen.size, scale: 1, time: 0)
        afterFocus()
        return try XCTUnwrap(screen.typing)
    }

    func testAPressOnTheTitleBarKeepsTheFieldFocused() throws {
        let screen = try nameScreen(width: 200)
        XCTAssertTrue(screen.focus(on: "name"))
        screen.click(CGPoint(x: 100, y: -10))
        XCTAssertTrue(screen.editing)
        screen.down(CGPoint(x: 100, y: 90), button: 0, clicks: 1, modifiers: 0)
        XCTAssertFalse(screen.editing)
    }

    func testAPressAroundAnEmbeddedScreenEndsItsEditing() throws {
        let size = CGSize(width: 200, height: 100)
        let window = try Screen(document: LoomCompiler.compile("Media(\"screen:child\").padding(20).frame(width: 200, height: 100)"), title: "", size: size, state: [:])
        let child = try Screen(document: LoomCompiler.compile("VStack { TextField(\"Name\").id(\"name\") }"), title: "", size: size, state: [:])
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        XCTAssertTrue(child.focus(on: "name"))
        window.down(CGPoint(x: 5, y: 5), button: 0, clicks: 1, modifiers: 0)
        XCTAssertFalse(child.editing)
    }

    private func point(_ screen: Screen, _ session: UInt32, on letter: Int, _ part: CGFloat = 0.5) throws -> CGPoint {
        let left = try XCTUnwrap(screen.caret(session, letter..<letter)), right = try XCTUnwrap(screen.caret(session, letter + 1..<letter + 1))
        return CGPoint(x: left.minX + (right.minX - left.minX) * part, y: left.midY)
    }

    func testAGrowingFieldIsAsTallAsTheLinesItDraws() throws {
        for padding in ["", ".padding(leading: 30)", ".padding(h: 16)"] {
            for width in stride(from: 120, through: 200, by: 2) {
                let screen = try open("""
                state note = "hello wonderful world of things"
                VStack { TextField("Note", text: $note).lineLimit(4)\(padding).id("note").frame(width: \(width)) }
                """, size: CGSize(width: 300, height: 200))
                let rows = try focusedField(screen, "note").rows(), field = try element(screen, "note")
                XCTAssertEqual(field.frame.height, LoomFieldLine.fieldHeight(lines: rows.count, advance: screen.fieldFont(field).line.advance), "\(width) \(padding)")
            }
        }
    }

    func testAHostSetsTheInsetOfSingleLineFields() throws {
        let document = try LoomCompiler.compile("""
        state code = "+44"
        VStack(alignment: .leading, spacing: 0) {
            TextField("", text: $code).id("code").frame(width: 34, height: 28)
            TextField("", text: $code).lineLimit(3).id("note").frame(width: 34, height: 40)
        }
        """)
        for (inset, start) in [(nil, 10.0), (0, 2), (4, 6)] as [(CGFloat?, Double)] {
            let screen = try Screen(document: document, title: "", size: CGSize(width: 100, height: 80), state: [:])
            if let inset { screen.textFieldInset = inset }
            screen.frame(screen.size, scale: 1, time: 0)
            func caret(_ id: String, at offset: Int, after key: String) throws -> Double {
                let e = try element(screen, id), field = try focusedField(screen, id) { screen.key(key, modifiers: 0) }
                screen.frame(screen.size, scale: 1, time: 0)
                return Double(try field.caret(offset).minX - screen.window(e).apply(.zero).x)
            }
            XCTAssertEqual(try caret("code", at: 0, after: "home"), start)
            XCTAssertEqual(try caret("note", at: 0, after: "home"), 10)
            let end = try caret("code", at: 3, after: "end")
            XCTAssertLessThanOrEqual(end, 32 - start)
            XCTAssertEqual(end < 32 - start, start == 2, "\(end)")
        }
    }

    func testAScreenReaderReadsTheEditMenuOfAnEmbeddedScreen() throws {
        let child = try open("""
        state note = "one two"
        VStack { TextField("Note", text: $note).id("note").fillWidth() }
        """, size: CGSize(width: 300, height: 400))
        XCTAssertTrue(child.focus(on: "note"))
        child.frame(child.size, scale: 1, time: 0)
        let field = try XCTUnwrap(child.typing), size = CGSize(width: 400, height: 460)
        let window = try Screen(document: LoomCompiler.compile("ZStack(alignment: .topLeading) { Media(\"screen:child\").frame(width: 300, height: 400).margin(leading: 100, top: 50) }"),
                                title: "", size: size, state: [:])
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        let page = try XCTUnwrap(window.accessNodes().first)
        XCTAssertEqual(page.label, "Note")
        field.select(0..<3)
        window.down(try point(child, field.session, on: 1), button: 1, clicks: 1, modifiers: 0)
        let menu = try XCTUnwrap(child.openMenu), nodes = window.accessNodes()
        XCTAssertEqual(nodes.map(\.label), menu.rows.map(\.title))
        XCTAssertEqual(nodes.map(\.role), menu.rows.map { _ in .menuItem })
        XCTAssertEqual(nodes.filter(\.enabled).map(\.label), ["Cut", "Copy", "Paste", "Delete", "Select All"])
        XCTAssertEqual(nodes.first?.frame, menu.rows.first?.frame)
        XCTAssertTrue(child.takes("down", modifiers: 0))
        XCTAssertEqual(window.accessNodes().filter(\.focused).map(\.label), ["Cut"])
        child.perform(page, .edit, value: .nan, text: "x")
        XCTAssertEqual(field.edit.text, "one two")
        for label in ["Undo", "Select All"] {
            XCTAssertNotNil(child.openMenu)
            let node = try XCTUnwrap(nodes.first { $0.label == label })
            node.screen?.perform(node, .press, value: .nan, text: "")
        }
        XCTAssertNil(child.openMenu)
        XCTAssertEqual(field.edit.selected, "one two")
        XCTAssertEqual(window.accessNodes().map(\.label), ["Note"])
        window.down(try point(child, field.session, on: 1), button: 1, clicks: 1, modifiers: 0)
        XCTAssertNotNil(child.openMenu)
        window.makeWay()
        XCTAssertNil(child.openMenu)
    }

    func testARightClickOnEitherHalfOfASelectedLetterKeepsTheSelection() throws {
        let screen = try open("""
        state note = "one two"
        VStack { TextField("Note", text: $note).id("note").fillWidth() }
        """, size: CGSize(width: 300, height: 400))
        XCTAssertTrue(screen.focus(on: "note"))
        screen.frame(screen.size, scale: 1, time: 0)
        let field = try XCTUnwrap(screen.typing)
        for (letter, part, kept) in [(0, 0.25, true), (2, 0.25, true), (2, 0.75, true), (3, 0.25, false), (6, 0.75, false)] {
            field.select(0..<3)
            screen.frame(screen.size, scale: 1, time: 0)
            screen.down(try point(screen, field.session, on: letter, part), button: 1, clicks: 1, modifiers: 0)
            XCTAssertEqual(field.edit.selected, kept ? "one" : "")
            XCTAssertEqual(screen.openMenu?.enabled.contains(.copy), kept)
            screen.key("escape", modifiers: 0)
        }
    }
}
