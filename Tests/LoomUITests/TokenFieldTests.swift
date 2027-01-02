import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TokenFieldTests: XCTestCase {
    static let source = """
    state toks = [["id": 1, "title": "Alice"], ["id": 2, "title": "Bob Smith"], ["id": 3, "title": "Charlie Brown"]]
    state q = ""
    state seen = ""
    state removed = 0
    VStack(spacing: 0, alignment: .leading) { TokenField("Find", text: $q, tokens: toks, failed: [2]).id("t").frame(width: 340).onChange { seen = newValue }.onRemove { removed = id }; Spacer() }
    """

    private struct Screen {
        let window: NSWindow, view: LoomMacPageView
        var responds: Bool { window.firstResponder === view && view.focusedFieldId == "t" }
        var field: (flags: UInt8, editor: CGRect, visible: CGRect, text: String, chips: [(id: Int64, frame: CGRect, chosen: Bool)])? {
            guard let element = view.element(id: "t"), let key = view.read.elements.first(where: { $0.value === element })?.key,
                  var reply = view.session.handle?.observe([.string("tokenField"), .int(Int(truncatingIfNeeded: key))]),
                  let flags = reply.byte(), reply.integer(4) != nil, let editor = reply.rect(), let visible = reply.rect(),
                  reply.double() != nil, let text = reply.text(), let count = reply.count() else { return nil }
            var chips: [(Int64, CGRect, Bool)] = []
            for _ in 0..<count {
                guard let id = reply.integer(8), reply.text() != nil, let frame = reply.rect(), let state = reply.byte() else { return nil }
                chips.append((Int64(bitPattern: id), frame.offsetBy(dx: element.frame.minX, dy: element.frame.minY), state & 1 != 0))
            }
            return (flags, editor.offsetBy(dx: element.frame.minX, dy: element.frame.minY), visible, text, chips)
        }
        var chosen: [Int64] { field?.chips.filter(\.chosen).map(\.id) ?? [] }

        func value(_ name: String) -> Value? { view.updateNow(); return view.runtime.value(of: name) }

        func set(_ name: String, _ value: Value) { view.runtime.set(name, value); view.updateNow() }

        func command(_ selector: Selector) { view.doCommand(by: selector); view.updateNow() }

        func type(_ text: String) { view.insertText(text, replacementRange: view.selectedRange()); view.updateNow() }

        func mark(_ text: String) {
            view.setMarkedText(text, selectedRange: NSRange(location: (text as NSString).length, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
            view.updateNow()
        }

        func chip(_ id: Int64) throws -> CGRect { try XCTUnwrap(field?.chips.first { $0.id == id }?.frame) }

        func click(_ point: CGPoint) {
            send(.leftMouseDown, to: view, point, at: 1)
            send(.leftMouseUp, to: view, point, at: 1.1)
            view.updateNow()
        }

        func clickTitle(_ id: Int64) throws { let chip = try chip(id); click(CGPoint(x: chip.minX + 12, y: chip.midY)) }

        func clickClear(_ id: Int64) throws { let chip = try chip(id); click(CGPoint(x: chip.maxX - 14, y: chip.midY)) }

        func scroll(_ dy: Int32, at point: CGPoint) {
            view.scrollWheel(with: wheel(dy: dy), at: point)
            view.updateNow()
        }

        var people: [LoomAccessibilityElement] { view.accessibilityChildren()?.compactMap { $0 as? LoomAccessibilityElement }.filter { $0.accessibilityRole() == .button } ?? [] }
    }

    private func make(_ source: String = TokenFieldTests.source, size: CGSize = CGSize(width: 400, height: 200), theme: LoomTheme = .light) throws -> Screen {
        let window = makeWindow(frame: NSRect(origin: .zero, size: size))
        let view = openPage(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: theme, localize: { $0 }), frame: NSRect(origin: .zero, size: size), trust: .app)
        window.contentView = view
        view.updateNow()
        addTeardownBlock { window.close() }
        return Screen(window: window, view: view)
    }

    private func focused(_ source: String = TokenFieldTests.source) throws -> Screen {
        let screen = try make(source)
        XCTAssertTrue(screen.view.focusField(id: "t"))
        return screen
    }

    private let left = #selector(NSResponder.moveLeft(_:)), right = #selector(NSResponder.moveRight(_:))
    private let delete = #selector(NSResponder.deleteBackward(_:)), enter = #selector(NSResponder.insertNewline(_:))

    func testTokenEditorIsDrawnAtTheInputRectangle() throws {
        let screen = try make()
        let element = try XCTUnwrap(screen.view.element(id: "t"))
        XCTAssertTrue(screen.view.subviews.isEmpty)
        let field = try XCTUnwrap(screen.field)
        XCTAssertEqual(field.editor, field.visible.offsetBy(dx: element.frame.minX, dy: element.frame.minY))
        XCTAssertEqual(element.style.font.size, 13)
        XCTAssertEqual(element.style.text, "Find")
        XCTAssertFalse(screen.responds)
        XCTAssertEqual(try XCTUnwrap(screen.field).flags & 4, 0, "the chips take the place of the placeholder")
        screen.set("toks", .list([]))
        XCTAssertEqual(try XCTUnwrap(screen.field).flags & 4, 4)
        XCTAssertEqual(screen.field?.editor.size, CGSize(width: 330, height: 16))
    }

    func testTypedTextReachesTheDocumentAndTheDocumentTextReachesTheInput() throws {
        let screen = try focused()
        screen.type("hello")
        XCTAssertEqual(screen.value("q"), .string("hello"))
        XCTAssertEqual(screen.value("seen"), .string("hello"))
        screen.set("q", .string("abc"))
        XCTAssertEqual(screen.field?.text, "abc")
        XCTAssertEqual(screen.view.selectedRange(), NSRange(location: 3, length: 0))
        XCTAssertEqual(screen.value("seen"), .string("hello"))
    }

    func testOnlyLineBreaksLeaveTheTextAsItIs() throws {
        let screen = try focused()
        screen.type("hello world")
        screen.command(#selector(NSResponder.moveToBeginningOfDocument(_:)))
        for _ in 0..<5 { screen.command(#selector(NSResponder.moveRightAndModifySelection(_:))) }
        screen.type("\n")
        XCTAssertEqual(screen.field?.text, "hello world")
        screen.type("a\nb")
        XCTAssertEqual(screen.field?.text, "a b world")
        XCTAssertEqual(screen.value("q"), .string("a b world"))
    }

    func testMarkedTextIsSentWhileItIsComposedCancelledAndCommitted() throws {
        let screen = try focused()
        screen.mark("nih")
        XCTAssertTrue(screen.view.hasMarkedText())
        XCTAssertEqual(screen.value("q"), .string("nih"))
        XCTAssertEqual(try XCTUnwrap(screen.field).flags & 4, 0)
        screen.mark("")
        XCTAssertEqual(screen.value("q"), .string(""))
        screen.mark("ka")
        screen.view.insertText("K", replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertFalse(screen.view.hasMarkedText())
        XCTAssertEqual(screen.value("q"), .string("K"))
        screen.mark("x")
        screen.view.unmarkText()
        XCTAssertEqual(screen.value("q"), .string("Kx"))
    }

    func testDeleteAndTheArrowsChooseAndRemoveWhileTheInputKeepsItsText() throws {
        let screen = try focused()
        screen.command(delete)
        XCTAssertEqual(screen.chosen, [3])
        screen.command(enter)
        XCTAssertEqual(screen.chosen, [3])
        screen.command(left)
        XCTAssertEqual(screen.chosen, [2])
        screen.command(right)
        screen.command(right)
        XCTAssertEqual(screen.chosen, [])
        screen.command(delete)
        screen.command(delete)
        XCTAssertEqual(screen.value("removed"), .int(3))
        screen.type("abc")
        screen.command(enter)
        XCTAssertEqual(screen.field?.text, "abc")
        screen.command(#selector(NSText.selectAll(_:)))
        screen.command(delete)
        XCTAssertEqual(screen.field?.text, "")
        XCTAssertEqual(screen.value("q"), .string(""))
        XCTAssertEqual(screen.chosen, [])
    }

    func testDeleteAtTheStartOfTextWithMarkedCharactersStaysInTheInput() throws {
        let screen = try focused()
        screen.mark("ni")
        screen.command(#selector(NSResponder.moveToBeginningOfDocument(_:)))
        XCTAssertFalse(screen.view.command(NSStringFromSelector(delete)) { nil })
        XCTAssertEqual(screen.chosen, [])
    }

    func testTheLeftArrowMovesIntoRightToLeftText() throws {
        let screen = try focused()
        screen.type("שלום")
        screen.command(#selector(NSResponder.moveToBeginningOfDocument(_:)))
        screen.command(left)
        XCTAssertEqual(screen.view.selectedRange(), NSRange(location: 1, length: 0))
        XCTAssertEqual(screen.chosen, [])
    }

    func testAClickOnAChipWhileTheInputRespondsChoosesItAndKeepsTheInput() throws {
        let screen = try focused()
        screen.type("zz")
        try screen.clickTitle(1)
        XCTAssertTrue(screen.responds)
        XCTAssertTrue(try XCTUnwrap(screen.field).flags & 2 != 0)
        XCTAssertEqual(screen.chosen, [1])
        XCTAssertEqual(screen.field?.text, "zz")
        try screen.clickClear(2)
        XCTAssertEqual(screen.value("removed"), .int(2))
        XCTAssertTrue(screen.responds)
    }

    func testAClickOnAChipFocusesTheFieldSoDeleteRemovesThePerson() throws {
        let screen = try make()
        XCTAssertTrue(screen.window.makeFirstResponder(screen.view))
        let chip = try screen.chip(2)
        XCTAssertFalse(screen.view.acceptsFirstMouse(for: event(screen.view, .leftMouseDown, CGPoint(x: chip.midX, y: chip.midY))))
        try screen.clickTitle(2)
        XCTAssertTrue(screen.responds)
        screen.window.firstResponder?.doCommand(by: delete)
        XCTAssertEqual(screen.value("removed"), .int(2))
    }

    func testThePageFollowsTheFirstResponderBothWays() throws {
        let source = """
        state toks = [["id": 1, "title": "Alice"]]
        state other = [["id": 2, "title": "Bob"]]
        state log = ""
        VStack(spacing: 4, alignment: .leading) {
            TokenField("A", tokens: toks).id("t").frame(width: 300).onFocus { log = log + (focused ? "a+" : "a-") }
            TokenField("B", tokens: other).id("u").frame(width: 300).onFocus { log = log + (focused ? "b+" : "b-") }
            Spacer()
        }
        """
        let screen = try make(source)
        XCTAssertTrue(screen.view.focusField(id: "t"))
        XCTAssertTrue(try XCTUnwrap(screen.field).flags & 2 != 0)
        XCTAssertEqual(screen.value("log"), .string("a+"))
        XCTAssertTrue(screen.view.focusField(id: "u"))
        screen.view.updateNow()
        XCTAssertTrue(screen.window.firstResponder === screen.view && screen.view.focusedFieldId == "u")
        XCTAssertEqual(screen.value("log"), .string("a+a-b+"))
        screen.command(#selector(NSResponder.insertBacktab(_:)))
        screen.view.updateNow()
        XCTAssertTrue(screen.responds)
        screen.window.makeFirstResponder(nil)
        screen.view.updateNow()
        XCTAssertFalse(try XCTUnwrap(screen.field).flags & 2 != 0)
        XCTAssertEqual(screen.value("log"), .string("a+a-b+b-a+a-"))
    }

    func testADisabledFieldGivesUpItsInputAndIgnoresPressesAndKeys() throws {
        let screen = try focused("""
        state locked = false
        state toks = [["id": 1, "title": "Alice"], ["id": 2, "title": "Bob Smith"]]
        state removed = 0
        VStack(spacing: 0, alignment: .leading) { TokenField("Find", tokens: toks).id("t").frame(width: 340).onRemove { removed = id }.disabled(locked); Spacer() }
        """)
        screen.set("locked", .bool(true))
        XCTAssertFalse(screen.responds)
        XCTAssertFalse(screen.view.isEditable)
        XCTAssertEqual(try XCTUnwrap(screen.field).flags & 1, 0)
        try screen.clickClear(2)
        XCTAssertFalse(screen.view.command(NSStringFromSelector(delete)) { nil })
        XCTAssertFalse(screen.responds)
        XCTAssertEqual(screen.value("removed"), .int(0))
        XCTAssertEqual(screen.people.first?.accessibilityPerformPress(), false)
        screen.set("locked", .bool(false))
        XCTAssertEqual(try XCTUnwrap(screen.field).flags & 1, 1)
    }

    func testAnOverflowingFieldScrollsUnderTheWheelClipsItsInputAndHidesPeopleOutOfSight() throws {
        let many = (1...14).map { "[\"id\": \($0), \"title\": \"Person number \($0)\"]" }.joined(separator: ", ")
        let screen = try make("""
        state toks = [\(many)]
        VStack(spacing: 0, alignment: .leading) { TokenField("Find", tokens: toks).id("t").frame(width: 340); Spacer() }
        """)
        let field = try XCTUnwrap(screen.view.element(id: "t")).frame
        let first = try XCTUnwrap(screen.people.first), shown = first.accessibilityFrame()
        XCTAssertEqual(field.height, 108)
        XCTAssertEqual(try XCTUnwrap(screen.field).flags & 8, 8)
        XCTAssertEqual(shown, screen.window.convertToScreen(screen.view.convert(try screen.chip(1), to: nil)))
        XCTAssertEqual((screen.view.accessibilityHitTest(CGPoint(x: shown.midX, y: shown.midY)) as? NSAccessibilityElement)?.accessibilityLabel(), "Person number 1")
        XCTAssertGreaterThan(try XCTUnwrap(screen.field).editor.minY, field.maxY - 16)
        XCTAssertNotEqual(screen.field?.visible.size, screen.field?.editor.size)
        let point = CGPoint(x: field.minX + 20, y: field.minY + 20)
        XCTAssertEqual(screen.view.interactiveRegion(at: point)?.id, "t")
        XCTAssertNil(screen.view.interactiveRegion(at: CGPoint(x: point.x, y: field.maxY + 20)))
        screen.scroll(-400, at: point)
        XCTAssertEqual(first.accessibilityFrame(), .zero)
        XCTAssertFalse(field.intersects(try screen.chip(1)))
        XCTAssertLessThanOrEqual(try XCTUnwrap(screen.field).editor.maxY, field.maxY)
        XCTAssertEqual(screen.field?.visible.size, screen.field?.editor.size)
        screen.scroll(400, at: point)
        XCTAssertEqual(first.accessibilityFrame(), shown)
        XCTAssertNotEqual(screen.field?.visible.size, screen.field?.editor.size)
    }

    func testVoiceOverListsStablePeopleAndTheInputAndDropsThemWithTheField() throws {
        let screen = try make("""
        state shown = true
        state toks = [["id": 1, "title": "Alice"], ["id": 2, "title": "Bob"]]
        VStack(spacing: 0, alignment: .leading) { if shown { TokenField("Find", tokens: toks).id("t").frame(width: 340) }; Spacer() }
        """)
        let people = screen.people
        XCTAssertEqual(people.map { $0.accessibilityLabel() }, ["Alice", "Bob"])
        XCTAssertEqual(people.map { $0.accessibilityRole() }, [.button, .button])
        XCTAssertEqual(people.map { $0.isAccessibilitySelected() }, [false, false])
        XCTAssertTrue(screen.view.accessibilityChildren()?.contains { ($0 as? LoomAccessibilityElement)?.accessibilityRole() == .textField } == true)
        XCTAssertTrue(people[1].accessibilityPerformPress())
        screen.view.updateNow()
        XCTAssertEqual(screen.chosen, [2])
        XCTAssertTrue(screen.responds)
        XCTAssertTrue(people[1].isAccessibilitySelected())
        screen.set("toks", .list([.record(["id": .int(2), "title": .string("Robert")]), .record(["id": .int(1), "title": .string("Alice")])]))
        XCTAssertTrue(screen.people.first === people[1])
        XCTAssertTrue(screen.people.last === people[0])
        XCTAssertEqual(people[1].accessibilityLabel(), "Robert")
        screen.set("shown", .bool(false))
        XCTAssertNil(screen.view.editing)
        XCTAssertNil(screen.field)
        XCTAssertEqual(people[0].accessibilityFrame(), .zero)
    }

    func testTextLongerThanTheFieldScrollsWithTheCaret() throws {
        for text in ["a search for many people with long names", "חיפוש אחר אנשים רבים עם שמות ארוכים מאוד"] {
            let screen = try make("""
            state q = "\(text)"
            VStack(spacing: 0, alignment: .leading) { TokenField("Find", text: $q, tokens: [["id": 1, "title": "Alice"]]).id("t").frame(width: 220); Spacer() }
            """)
            let input = screen.view, editor = try XCTUnwrap(screen.field).editor
            func isVisible(_ character: Int) -> Bool {
                let frame = input.firstRect(forCharacterRange: NSRange(location: character, length: 1), actualRange: nil)
                let rect = input.convert(screen.window.convertFromScreen(frame), from: nil)
                return !frame.isEmpty && rect.minX >= editor.minX - 0.5 && rect.maxX <= editor.maxX + 0.5
            }
            let last = text.utf16.count - 1
            XCTAssertTrue(isVisible(0) && !isVisible(last), "a field without focus shows the start of \(text)")
            XCTAssertTrue(input.focusField(id: "t"))
            screen.command(#selector(NSText.selectAll(_:)))
            screen.command(delete)
            for character in text { screen.type(String(character)) }
            XCTAssertTrue(isVisible(last) && !isVisible(0), "the end of \(text) is shown while it is typed")
            screen.command(#selector(NSResponder.moveToBeginningOfDocument(_:)))
            XCTAssertTrue(isVisible(0), text)
            screen.command(#selector(NSResponder.moveToEndOfDocumentAndModifySelection(_:)))
            XCTAssertTrue(isVisible(last), text)
            screen.command(delete)
            XCTAssertEqual(try XCTUnwrap(screen.field).editor.minX - editor.minX, 0, text)
        }
    }
}
