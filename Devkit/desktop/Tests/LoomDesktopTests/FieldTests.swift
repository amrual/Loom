@testable import LoomDesktop
@_spi(LoomDesktop) @testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class FieldTests: DesktopTextTestCase {
    func testUnboundFieldKeepsTypedText() throws {
        let screen = try nameScreen(), field = try focusedField(screen, "name")
        for letter in ["a", "b"] {
            screen.type(letter)
            screen.frame(screen.size, scale: 1, time: 0)
        }
        XCTAssertEqual(field.edit.text, "ab")
    }

    private func nameScreen(width: CGFloat = 300) throws -> Screen {
        try open(#"VStack { TextField("Name").id("name") }"#, size: CGSize(width: width, height: 100))
    }

    private func focusedField(_ screen: Screen, _ id: String, afterFocus: () -> Void = {}) throws -> TypedField {
        XCTAssertTrue(screen.focus(on: id))
        screen.frame(screen.size, scale: 1, time: 0)
        afterFocus()
        return try XCTUnwrap(screen.typing)
    }

    func testReturnHandsASecretFieldToTheHost() throws {
        let screen = try open(#"VStack { TextField("Password").secretField("password") }"#, size: CGSize(width: 300, height: 100))
        var submitted: [String] = []
        screen.submitted = { submitted.append("\($0) \($1)") }
        _ = try focusedField(screen, "password") { screen.type("hunter") }
        screen.key("enter", modifiers: 0)
        XCTAssertEqual(submitted, ["password hunter"])
    }

    func testFieldRejectsTextItsAllowPatternDoesNotMatch() throws {
        let screen = try open("""
        state amount = ""
        VStack { TextField("Amount", text: $amount).allow("[0-9.,]").id("amount") }
        """), field = try focusedField(screen, "amount")
        screen.type("12")
        field.select(0..<2)
        screen.type("abc")
        screen.paste("abc")
        screen.edit(1, session: field.session, range: nil, text: "abc", selected: nil)
        screen.edit(2, session: field.session, range: nil, text: "", selected: nil)
        XCTAssertEqual(field.edit.text, "12")
        XCTAssertEqual(field.edit.selection, 0..<2)
    }

    func testBoundFieldShowsAValueRestoredByItsAction() throws {
        let screen = try open("""
        state code = ""
        VStack { TextField("Code", text: $code).onChange { if code == "1234" { code = "123" } }.id("code") }
        """), field = try focusedField(screen, "code")
        for text in ["123", "4"] {
            screen.type(text)
            screen.frame(screen.size, scale: 1, time: 0)
        }
        XCTAssertEqual(field.edit.text, "123")
    }

    private func tabForm(middleHidden: Bool, focusable: Bool) throws -> Screen {
        try open("""
        state hidden = \(middleHidden)
        state include = \(focusable)
        VStack {
            TextField("First").id("first")
            VStack { TextField("Middle").id("middle").focusable(\(focusable)) }.hidden(hidden)
            VStack { TextField("Last").id("last") }.focusable(include)
        }
        """, size: CGSize(width: 300, height: 200))
    }

    private func tab(_ screen: Screen, back: Bool = false) -> String? {
        screen.key("tab", modifiers: back ? 1 : 0)
        return screen.accessNodes().first(where: \.focused)?.label
    }

    func testTabSkipsOptedOutFieldsWithoutBlockingExplicitFocus() throws {
        let screen = try tabForm(middleHidden: false, focusable: false)
        XCTAssertTrue(screen.focus(on: "last"))
        XCTAssertEqual(tab(screen, back: true), "First")
        XCTAssertEqual(tab(screen), "First")

        screen.change(0) { $0.set("include", .bool(true)) }
        screen.frame(screen.size, scale: 1, time: 1)
        XCTAssertEqual(tab(screen), "Last")
        XCTAssertEqual(tab(screen, back: true), "First")
        XCTAssertTrue(screen.focus(on: "middle"))
        screen.frame(screen.size, scale: 1, time: 2)
        XCTAssertEqual(screen.rustFieldElement?.style.id, "middle")
        XCTAssertEqual(screen.accessNodes().first(where: \.focused)?.label, "Middle")
    }

    func testFocusOnlyVisitsTheSelectedPagerPage() throws {
        let size = CGSize(width: 300, height: 200)
        let screen = try open("""
        state page = 0
        on check() { emit("current", focusedField) }
        Pager(selection: $page) {
            VStack { TextField("First").id("first") }
            VStack { TextField("Second").id("second") }
        }
        """, size: size)
        func current(tab modifiers: UInt32? = nil) -> String? {
            if let modifiers { screen.key("tab", modifiers: modifiers) }
            screen.send("check")
            return events.last
        }
        XCTAssertFalse(screen.focus(on: "second"))
        XCTAssertTrue(screen.focus(on: "first"))
        XCTAssertEqual(current(tab: 0), "current first")
        XCTAssertEqual(current(tab: 1), "current first")

        screen.change(0) { $0.set("page", .int(1)) }
        screen.frame(size, scale: 1, time: 1)
        XCTAssertFalse(screen.editing)
        XCTAssertEqual(current(), "current ")
        XCTAssertFalse(screen.focus(on: "first"))
        XCTAssertTrue(screen.focus(on: "second"))
        XCTAssertEqual(current(tab: 1), "current second")
    }

    func testFocusLeavesAnInactiveAlternative() throws {
        let screen = try open("""
        ViewThatFits {
            VStack { TextField("Wide").id("wide") }.frame(minWidth: 500)
            TextField("Narrow").id("narrow")
        }
        """, size: CGSize(width: 300, height: 100))
        XCTAssertFalse(screen.focus(on: "wide"))
        XCTAssertTrue(screen.focus(on: "narrow"))
        screen.frame(CGSize(width: 600, height: 100), scale: 1, time: 1)
        XCTAssertFalse(screen.editing)
        XCTAssertTrue(screen.focus(on: "wide"))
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

    func testFocusedFieldTracksTheNearestIdAndClearsOnBlur() throws {
        let size = CGSize(width: 300, height: 200)
        let screen = try open("""
        state query = ""
        state locked = false
        state shown = true
        on check() { emit("current", focusedField) }
        VStack {
            SearchField("Search", text: $query).id("search").disabled(locked)
                .onFocus { emit("focus", focused, focusedField) }
            if shown { VStack { TextField("Name") }.id("group") }
            TextField("Password").secretField("password")
            Text("[" + focusedField + "]")
        }
        """, size: size)
        XCTAssertTrue(screen.focus(on: "search"))
        XCTAssertTrue(screen.focus(on: "search"))
        screen.frame(size, scale: 1, time: 0.1)
        XCTAssertEqual(screen.accessNodes().last?.label, "[search]")
        screen.key("tab", modifiers: 0)
        screen.send("check")
        screen.key("tab", modifiers: 0)
        XCTAssertTrue(screen.editing)
        screen.send("check")
        screen.key("tab", modifiers: 1)
        screen.send("check")
        screen.key("escape", modifiers: 0)
        screen.send("check")
        XCTAssertEqual(events, ["focus true search", "focus false ", "current group", "current ", "current group", "current "])
        events.removeAll()
        XCTAssertTrue(screen.focus(on: "search"))
        screen.change(0) { $0.set("locked", .bool(true)) }
        screen.frame(size, scale: 1, time: 1)
        screen.key("tab", modifiers: 0)
        screen.send("check")
        screen.change(0) { $0.set("shown", .bool(false)) }
        screen.frame(size, scale: 1, time: 2)
        screen.frame(size, scale: 1, time: 3)
        XCTAssertEqual(screen.accessNodes().last?.label, "[]")
        screen.send("check")
        XCTAssertEqual(events, ["focus true search", "focus false ", "current group", "current "])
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

    func testWrappedFieldEdgesUseOriginalTextOffsets() throws {
        for secure in [false, true] {
            let text = String(repeating: secure ? "👩‍👧a" : "éé", count: 48)
            func shown(_ lines: Int) throws -> (screen: Screen, field: TypedField) {
                let screen = try open("""
                state text = "\(text)"
                VStack { TextField("Message", text: $text).secure(\(secure)).lineLimit(\(lines)).id("message").frame(width: 96) }
                """, size: CGSize(width: 300, height: 400))
                return (screen, try focusedField(screen, "message"))
            }
            let rows = try shown(40).field.rows(), (screen, field) = try shown(5)
            guard rows.count > 1 else { return XCTFail("Expected wrapped text") }
            for (start, key, end) in [(0, "end", rows[1].start), (text.utf16.count, "home", rows[rows.count - 1].start)] {
                field.select(start..<start)
                screen.key(key, modifiers: 0)
                XCTAssertEqual(field.edit.caret, end, "\(secure) \(key)")
            }
        }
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

    func testAPressThatLeavesAComposingFieldTellsTheHostOnce() throws {
        let screen = try open("""
        VStack(spacing: 0) { TextField("Note").limit(3).id("note"); Text("Next").id("next") }
        """)
        var heard: [String] = []
        screen.typed = { name, text, _ in heard.append(name + " " + text) }
        XCTAssertTrue(screen.focus(on: "note"))
        screen.frame(screen.size, scale: 1, time: 0)
        screen.edit(1, session: try XCTUnwrap(screen.editorSession), range: nil, text: "abcdef", selected: 6..<6)
        let next = try element(screen, "next")
        screen.click(screen.window(next).bounds(CGRect(origin: .zero, size: next.frame.size)).origin.applying(.init(translationX: 5, y: 5)))
        XCTAssertEqual(heard, ["note abc"])
    }
}
