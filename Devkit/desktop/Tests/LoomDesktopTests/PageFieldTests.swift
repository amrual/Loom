@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore

final class PageFieldTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 300, height: 400) }
    private let control: UInt32 = 18

    private func page(_ body: String) throws -> Screen { try open("state note = \"one two three\"\nstate other = \"abc def\"\nstate code = \"\"\nVStack { \(body) }") }

    private func draw(_ screen: Screen) { screen.frame(size, scale: 1, time: 0) }

    private func middle(_ screen: Screen, _ id: String) throws -> CGPoint {
        let e = try element(screen, id)
        return screen.window(e).apply(CGPoint(x: e.frame.width / 2, y: e.frame.height / 2))
    }

    private func place(_ screen: Screen, _ id: String, _ offset: Int) throws -> CGPoint { try searchPlace(screen, id, offset) }

    private func typing(_ screen: Screen, _ id: String, line: UInt = #line) throws -> TypedField {
        XCTAssertEqual(screen.rustFieldElement?.style.id, id, line: line)
        return try XCTUnwrap(screen.typing, line: line)
    }

    private let kinds = ["TextField(\"Note\", text: $note)", "TextField(\"Note\", text: $note).lineLimit(4)", "SearchField(\"Find\", text: $note)"]

    func testAFieldFocusedBeforeTheFirstPictureIsEditedByThePage() throws {
        for kind in kinds {
            let screen = try make("state note = \"one\"\nVStack { TextField(\"First\").id(\"first\"); \(kind).id(\"note\").fillWidth() }")
            XCTAssertTrue(screen.focus(on: "note"), kind)
            for _ in 0..<2 { draw(screen) }
            let field = try typing(screen, "note")
            screen.type("x")
            draw(screen)
            XCTAssertEqual(field.edit.text, "onex", kind)
            XCTAssertEqual(screen.runtime.value(of: "note")?.text, "onex", kind)
        }
    }

    func testAPressOnTheNextFieldTakesTheKeyboardThere() throws {
        for kind in kinds {
            let screen = try page("TextField(\"Other\", text: $other).id(\"other\").fillWidth(); \(kind).id(\"note\").fillWidth()")
            XCTAssertTrue(screen.focus(on: "other"))
            draw(screen)
            screen.click(try place(screen, "note", 4))
            draw(screen)
            let field = try typing(screen, "note")
            XCTAssertEqual(field.edit.selection, 4..<4, kind)
            screen.type("x")
            draw(screen)
            XCTAssertEqual([field.edit.text, screen.runtime.value(of: "other")?.text], ["one xtwo three", "abc def"], kind)
        }
    }

    func testARightClickKeepsTheUndoOfATypedText() throws {
        let screen = try open(twoFields)
        for (id, control) in [("draft", UInt32(18)), ("note", 18)] {
            let e = try element(screen, id), p = screen.window(e).apply(CGPoint(x: 20, y: e.frame.height / 2))
            screen.click(p)
            screen.frame(size, scale: 1, time: 0)
            for letter in ["h", "e", "l", "l", "o"] {
                screen.type(letter)
                screen.frame(size, scale: 1, time: 0)
            }
            XCTAssertEqual(screen.runtime.value(of: id)?.text, "hello", id)
            screen.click(p, button: 1)
            screen.frame(size, scale: 1, time: 0)
            XCTAssertEqual(screen.openMenu?.enabled.contains(.undo), true, id)
            screen.chooseRow(.undo)
            screen.frame(size, scale: 1, time: 0)
            XCTAssertEqual(screen.runtime.value(of: id)?.text, "", id)
            screen.key("z", modifiers: control | 1)
            screen.frame(size, scale: 1, time: 0)
            XCTAssertEqual(screen.runtime.value(of: id)?.text, "hello", id)
        }
    }

    func testAFieldTakesLettersAndUndoAfterItsMenuIsClosedWithEscape() throws {
        let screen = try open(twoFields), e = try element(screen, "draft"), p = screen.window(e).apply(CGPoint(x: 20, y: 12))
        screen.click(screen.window(try element(screen, "note")).apply(CGPoint(x: 20, y: 12)))
        screen.key("tab", modifiers: 0)
        screen.frame(size, scale: 1, time: 0)
        for letter in ["h", "e", "l", "l", "o"] { screen.type(letter) }
        screen.frame(size, scale: 1, time: 0)
        screen.click(p, button: 1)
        screen.frame(size, scale: 1, time: 0)
        XCTAssertNotNil(screen.openMenu)
        screen.key("escape", modifiers: 0)
        screen.frame(size, scale: 1, time: 0)
        XCTAssertNil(screen.openMenu)
        XCTAssertEqual(screen.rustFieldElement?.style.id, "draft")
        screen.type("x")
        screen.frame(size, scale: 1, time: 0)
        let text = try XCTUnwrap(screen.runtime.value(of: "draft")?.text)
        XCTAssertEqual([text.count, text.filter { $0 == "x" }.count], [6, 1])
        for _ in 0..<3 { screen.key("z", modifiers: control) }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(screen.runtime.value(of: "draft")?.text, "")
    }

    func testTheMenuKeepsTheSelectionAndOffersWhatCanBeDone() throws {
        let kept = Screen.copy
        defer { Screen.copy = kept }
        var copied: [String] = []
        Screen.copy = { copied.append($0); return true }
        for kind in kinds {
            let screen = try page("\(kind).id(\"note\").fillWidth()")
            XCTAssertTrue(screen.focus(on: "note"))
            draw(screen)
            let field = try typing(screen, "note")
            field.select(4..<8)
            draw(screen)
            func menu(_ offset: Int) throws -> PageMenu {
                screen.click(try place(screen, "note", offset), button: 1)
                draw(screen)
                return try XCTUnwrap(screen.openMenu, kind)
            }
            XCTAssertEqual(try menu(6).enabled, [.cut, .copy, .paste, .delete, .selectAll], kind)
            XCTAssertEqual(field.edit.selection, 4..<8, kind)
            screen.chooseRow(.cut)
            draw(screen)
            XCTAssertEqual([field.edit.text, copied.popLast()], ["one three", "two "], kind)
            XCTAssertEqual(try menu(2).enabled, [.undo, .paste, .selectAll], kind)
            XCTAssertEqual(field.edit.selection, 2..<2, kind)
            screen.chooseRow(.undo)
            draw(screen)
            XCTAssertEqual(field.edit.text, "one two three", kind)
            XCTAssertTrue(try menu(2).enabled.contains(.redo), kind)
            screen.chooseRow(.redo)
            draw(screen)
            XCTAssertEqual(field.edit.text, "one three", kind)
            _ = try menu(2)
            screen.chooseRow(.selectAll)
            draw(screen)
            XCTAssertEqual(try menu(2).enabled, [.undo, .cut, .copy, .paste, .delete], kind)
            screen.chooseRow(.delete)
            draw(screen)
            XCTAssertEqual(field.edit.text, "", kind)
        }
    }

    func testEveryKindOfFieldIsTypedInThePage() throws {
        for body in ["TextField(\"Key\", text: $note).secure()", "TextField(\"Key\").secretField(\"kept\")", "CodeField(count: 5, code: $code)", "TokenField(\"To\", text: $note, tokens: [])"] {
            let screen = try page("\(body).id(\"key\").fillWidth()")
            XCTAssertTrue(screen.focus(on: "key"))
            draw(screen)
            XCTAssertEqual(screen.rustFieldElement?.style.id, "key", body)
            screen.type("7")
            draw(screen)
            XCTAssertEqual(screen.typing?.edit.text.hasSuffix("7") == true || screen.runtime.value(of: "code") == "7", true, body)
        }
    }

    func testTheMiddleButtonPastesAtItsPlaceAndNotOverTheSelection() throws {
        let kept = Screen.pasteSelection
        defer { Screen.pasteSelection = kept }
        for kind in kinds {
            let screen = try page("\(kind).id(\"note\").fillWidth()")
            Screen.pasteSelection = { screen.paste("new ") }
            XCTAssertTrue(screen.focus(on: "note"))
            draw(screen)
            try typing(screen, "note").select(0..<8)
            draw(screen)
            screen.click(try place(screen, "note", 4), button: 2)
            draw(screen)
            XCTAssertEqual(try typing(screen, "note").edit.text, "one new two three", kind)
        }
    }

    func testTextFromAnotherProgramLandsInTheFieldAsOneUndoStep() throws {
        let drops = [("big ", "one big two three", "big "), ("a\nb ", "one a\nb two three", "a\nb "), ("a\nb ", "one a b two three", "a b ")]
        for (kind, (dropped, expected, selected)) in zip(kinds, drops) {
            let screen = try page("\(kind).id(\"note\").fillWidth()")
            let spot = try place(screen, "note", 4)
            screen.carry(DraggedContent(text: dropped))
            XCTAssertTrue(screen.dropFiles(at: spot), kind)
            draw(screen)
            let field = try typing(screen, "note")
            XCTAssertEqual([field.edit.text, field.edit.selected], [expected, selected], kind)
            XCTAssertEqual(field.edit.undoDepth, 1, kind)
            screen.key("z", modifiers: control)
            draw(screen)
            XCTAssertEqual(field.edit.text, "one two three", kind)
        }
        for options in [".secure()", ".disabled(true)", ".allow(\"[a-c]\")"] {
            let screen = try page("TextField(\"Note\", text: $note).id(\"note\").fillWidth(); TextField(\"Other\", text: $other)\(options).id(\"other\").fillWidth()")
            XCTAssertTrue(screen.focus(on: "note"))
            draw(screen)
            screen.carry(DraggedContent(text: "xyz"))
            XCTAssertFalse(screen.dropFiles(at: try middle(screen, "other")), options)
            draw(screen)
            XCTAssertEqual(try typing(screen, "note").edit.text, "one two three", options)
            XCTAssertEqual(screen.runtime.value(of: "other")?.text, "abc def", options)
        }
    }
}
