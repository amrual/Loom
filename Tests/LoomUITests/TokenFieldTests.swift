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

    struct Screen {
        let window: NSWindow, view: LoomMacPageView
        var input: LoomMacPageView { view }
        var responds: Bool { window.firstResponder === view && view.focusedFieldId == "t" }
        var chosen: [Int] { people.enumerated().compactMap { $0.element[6] == .bool(true) ? $0.offset + 1 : nil } }

        func value(_ name: String) -> Value? { view.updateNow(); return view.runtime.value(of: name) }

        func set(_ name: String, _ value: Value) { view.runtime.set(name, value); view.updateNow() }

        func command(_ selector: Selector) {
            view.runCommand(selector, sender: nil)
            view.updateNow()
        }

        func type(_ text: String) { input.insertText(text, replacementRange: input.selectedRange()); view.updateNow() }

        func mark(_ text: String) {
            input.setMarkedText(text, selectedRange: NSRange(location: (text as NSString).length, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
            view.updateNow()
        }

        func chip(_ id: Int64) throws -> CGRect {
            try rect(XCTUnwrap(people.dropFirst(Int(id) - 1).first))
        }

        func rect(_ row: [Value]) -> CGRect {
            CGRect(x: row[7].asDouble ?? 0, y: row[8].asDouble ?? 0, width: row[9].asDouble ?? 0, height: row[10].asDouble ?? 0)
        }

        func event(_ type: NSEvent.EventType, _ point: CGPoint) -> NSEvent {
            NSEvent.mouseEvent(with: type, location: view.convert(point, to: nil), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)!
        }

        func click(_ point: CGPoint) {
            view.mouseDown(with: event(.leftMouseDown, point))
            view.mouseUp(with: event(.leftMouseUp, point))
            view.updateNow()
        }

        func clickTitle(_ id: Int64) throws { let chip = try chip(id); click(CGPoint(x: chip.minX + 12, y: chip.midY)) }

        func clickClear(_ id: Int64) throws { let chip = try chip(id); click(CGPoint(x: chip.maxX - 14, y: chip.midY)) }

        var spoken: (revision: UInt64, rows: [[Value]]) {
            guard var reader = view.session.handle?.observe([.string("accessIn"), .bool(false), .int(0), .int(0), .double(view.bounds.width), .double(view.bounds.height), .list([])]),
                  let revision = reader.integer(8), let size = reader.count(), var table = reader.slice(size),
                  table.integer(5) == 0x063149504c, let rows = table.values() else { return (0, []) }
            return (revision, rows.compactMap(\.asList))
        }

        var people: [[Value]] { spoken.rows.filter { $0[2] == .int(1) } }
        var field: [Value]? { spoken.rows.first { $0[2] == .int(10) } }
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

    private let delete = #selector(NSResponder.deleteBackward(_:))

    func testThePageShowsOneEditorAlongsideItsTokens() throws {
        let screen = try make()
        XCTAssertTrue(screen.view.subviews.isEmpty)
        XCTAssertEqual(screen.field?[12].asString, "Find")
        XCTAssertEqual(screen.people.count, 3)
        XCTAssertFalse(screen.responds)
        screen.set("toks", .list([]))
        XCTAssertEqual(screen.field?[12].asString, "Find")
        XCTAssertTrue(screen.people.isEmpty)
        XCTAssertEqual(screen.rect(try XCTUnwrap(screen.field)).width, 325)
    }

    func testTypedTextReachesTheDocumentAndTheDocumentTextReachesTheInput() throws {
        let screen = try focused()
        screen.type("hello")
        XCTAssertEqual(screen.value("q"), .string("hello"))
        XCTAssertEqual(screen.value("seen"), .string("hello"))
        screen.set("q", .string("abc"))
        XCTAssertEqual(screen.value("q")?.asString, "abc")
        XCTAssertEqual(screen.input.selectedRange(), NSRange(location: 3, length: 0))
        XCTAssertEqual(screen.value("seen"), .string("hello"))
    }

    func testOnlyLineBreaksLeaveTheTextAsItIs() throws {
        let screen = try focused()
        screen.type("hello world")
        screen.command(#selector(NSResponder.moveToBeginningOfDocument(_:)))
        for _ in 0..<5 { screen.command(#selector(NSResponder.moveRightAndModifySelection(_:))) }
        screen.type("\n")
        XCTAssertEqual(screen.value("q")?.asString, "hello world")
        XCTAssertTrue(screen.view.command("paste:") { "a\nb" })
        XCTAssertEqual(screen.value("q")?.asString, "a b world")
        XCTAssertEqual(screen.value("q"), .string("a b world"))
    }

    func testMarkedTextIsSentWhileItIsComposedCancelledAndCommitted() throws {
        let screen = try focused()
        screen.mark("nih")
        XCTAssertTrue(screen.input.hasMarkedText())
        XCTAssertEqual(screen.value("q"), .string("nih"))
        XCTAssertEqual(screen.view.markedRange().length, 3)
        screen.mark("")
        XCTAssertEqual(screen.value("q"), .string(""))
        screen.mark("ka")
        screen.input.insertText("K", replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertFalse(screen.input.hasMarkedText())
        XCTAssertEqual(screen.value("q"), .string("K"))
        screen.mark("x")
        screen.input.unmarkText()
        XCTAssertEqual(screen.value("q"), .string("Kx"))
    }

    func testDeleteAndTheArrowsChooseAndRemoveWhileTheInputKeepsItsText() throws {
        let screen = try focused()
        screen.view.automationKey("delete")
        XCTAssertEqual(screen.chosen, [3])
        screen.view.automationKey("return")
        XCTAssertEqual(screen.chosen, [3])
        screen.view.automationKey("left")
        XCTAssertEqual(screen.chosen, [2])
        screen.view.automationKey("right")
        screen.view.automationKey("right")
        XCTAssertEqual(screen.chosen, [])
        screen.view.automationKey("delete")
        screen.view.automationKey("delete")
        XCTAssertEqual(screen.value("removed"), .int(3))
        screen.type("abc")
        screen.view.automationKey("return")
        XCTAssertEqual(screen.value("q")?.asString, "abc")
        screen.command(#selector(NSText.selectAll(_:)))
        screen.view.automationKey("delete")
        XCTAssertEqual(screen.value("q")?.asString, "")
        XCTAssertEqual(screen.value("q"), .string(""))
        XCTAssertEqual(screen.chosen, [])
    }

    func testDeleteAtTheStartOfTextWithMarkedCharactersStaysInTheInput() throws {
        let screen = try focused()
        screen.input.setMarkedText("ni", selectedRange: NSRange(location: 0, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertTrue(screen.input.hasMarkedText())
        screen.view.automationKey("delete")
        XCTAssertEqual(screen.value("removed"), .int(0))
        XCTAssertEqual(screen.chosen, [])
    }

    func testTheLeftArrowMovesIntoRightToLeftText() throws {
        let screen = try focused()
        screen.type("שלום")
        screen.command(#selector(NSResponder.moveToBeginningOfDocument(_:)))
        screen.view.automationKey("left")
        XCTAssertEqual(screen.input.selectedRange(), NSRange(location: 1, length: 0))
        XCTAssertEqual(screen.chosen, [])
    }

    func testAClickOnAChipWhileTheInputRespondsChoosesItAndKeepsTheInput() throws {
        let screen = try focused()
        screen.type("zz")
        try screen.clickTitle(1)
        XCTAssertTrue(screen.responds)
        XCTAssertTrue(screen.view.focusedFieldId == "t")
        XCTAssertEqual(screen.chosen, [1])
        XCTAssertEqual(screen.value("q")?.asString, "zz")
        try screen.clickClear(2)
        XCTAssertEqual(screen.value("removed"), .int(2))
        XCTAssertTrue(screen.responds)
    }

    func testAClickOnAChipFocusesTheFieldSoDeleteRemovesThePerson() throws {
        let screen = try make()
        XCTAssertTrue(screen.window.makeFirstResponder(screen.view))
        let chip = try screen.chip(2)
        let event = screen.event(.leftMouseDown, CGPoint(x: chip.midX, y: chip.midY))
        XCTAssertEqual(screen.view.acceptsFirstMouse(for: event), LoomPlatformView.windowBridge.acceptsFirstMouse(screen.window))
        try screen.clickTitle(2)
        XCTAssertTrue(screen.responds)
        screen.view.automationKey("delete")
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
        XCTAssertTrue(screen.view.focusedFieldId == "t")
        XCTAssertEqual(screen.value("log"), .string("a+"))
        XCTAssertTrue(screen.view.focusField(id: "u"))
        screen.view.updateNow()
        XCTAssertEqual(screen.view.focusedFieldId, "u")
        XCTAssertEqual(screen.value("log"), .string("a+a-b+"))
        screen.command(#selector(NSResponder.insertBacktab(_:)))
        screen.view.updateNow()
        XCTAssertTrue(screen.responds)
        screen.window.makeFirstResponder(nil)
        screen.view.updateNow()
        XCTAssertFalse(screen.view.focusedFieldId == "t")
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
        XCTAssertFalse(screen.input.isEditable)
        XCTAssertFalse(screen.view.focusField(id: "t"))
        try screen.clickClear(2)
        XCTAssertFalse(screen.view.runCommand(delete, sender: nil))
        XCTAssertFalse(screen.responds)
        XCTAssertEqual(screen.value("removed"), .int(0))
        XCTAssertEqual(screen.people.first?[4], .bool(false))
        screen.set("locked", .bool(false))
        XCTAssertTrue(screen.view.focusField(id: "t"))
    }

    func testAnOverflowingFieldScrollsUnderTheWheelClipsItsInputAndHidesPeopleOutOfSight() throws {
        let many = (1...14).map { "[\"id\": \($0), \"title\": \"Person number \($0)\"]" }.joined(separator: ", ")
        let screen = try make("""
        state toks = [\(many)]
        VStack(spacing: 0, alignment: .leading) { TokenField("Find", tokens: toks).id("t").frame(width: 340); Spacer() }
        """)
        let field = try XCTUnwrap(screen.view.element(id: "t")).frame
        let first = try screen.chip(1)
        XCTAssertEqual(field.height, 108)
        XCTAssertLessThan(screen.people.filter { !screen.rect($0).isEmpty }.count, 14)
        XCTAssertEqual(screen.people.first?[12], .string("Person number 1"))
        XCTAssertTrue(screen.rect(try XCTUnwrap(screen.field)).isEmpty)
        let point = CGPoint(x: field.minX + 20, y: field.minY + 20)
        screen.view.scrollWheel(with: wheel(dy: -400), at: point)
        XCTAssertFalse(screen.people.contains { $0[12] == .string("Person number 1") && !screen.rect($0).isEmpty })
        let editor = screen.rect(try XCTUnwrap(screen.field))
        XCTAssertFalse(editor.isEmpty)
        XCTAssertLessThanOrEqual(editor.maxY, field.maxY)
        screen.view.scrollWheel(with: wheel(dy: 400), at: point)
        XCTAssertEqual(try screen.chip(1), first)
        XCTAssertTrue(screen.rect(try XCTUnwrap(screen.field)).isEmpty)
    }

    func testVoiceOverListsStablePeopleAndTheInputAndDropsThemWithTheField() throws {
        let screen = try make("""
        state shown = true
        state toks = [["id": 1, "title": "Alice"], ["id": 2, "title": "Bob"]]
        VStack(spacing: 0, alignment: .leading) { if shown { TokenField("Find", tokens: toks).id("t").frame(width: 340) }; Spacer() }
        """)
        let people = screen.people
        let alice = try XCTUnwrap(people.first), bob = try XCTUnwrap(people.last)
        XCTAssertEqual(people.map { $0[12].asString }, ["Alice", "Bob"])
        XCTAssertEqual(people.map { $0[6] }, [.bool(false), .bool(false)])
        XCTAssertNotNil(screen.field)
        let page = try XCTUnwrap(screen.view.session.handle?.id)
        XCTAssertTrue(screen.view.session.access(page, revision: screen.spoken.revision, part: UInt32(try XCTUnwrap(bob[1].asInt)), command: 14,
                                                 arguments: [bob[0], .bool(false), .int(0), .null, .string(""), .int(0), .int(0), .int(400), .int(200), .int(0)], reply: { _ = $0.text() }))
        screen.view.updateNow()
        XCTAssertEqual(screen.chosen, [2])
        XCTAssertNotNil(screen.view.editing)
        screen.set("toks", .list([.record(["id": .int(2), "title": .string("Robert")]), .record(["id": .int(1), "title": .string("Alice")])]))
        XCTAssertEqual(screen.people.map { $0[1] }, [bob[1], alice[1]])
        XCTAssertEqual(screen.people.first?[12], .string("Robert"))
        screen.set("shown", .bool(false))
        XCTAssertNil(screen.field)
        XCTAssertTrue(screen.people.isEmpty)
    }

    func testTextLongerThanTheFieldScrollsWithTheCaret() throws {
        for text in ["a search for many people with long names", "חיפוש אחר אנשים רבים עם שמות ארוכים מאוד"] {
            let screen = try make("""
            state q = "\(text)"
            VStack(spacing: 0, alignment: .leading) { TokenField("Find", text: $q, tokens: [["id": 1, "title": "Alice"]]).id("t").frame(width: 220); Spacer() }
            """)
            let input = screen.view
            let editor = screen.window.convertToScreen(input.convert(screen.rect(try XCTUnwrap(screen.field)), to: nil))
            func isVisible(_ character: Int) -> Bool {
                let rect = input.firstRect(forCharacterRange: NSRange(location: character, length: 0), actualRange: nil)
                return rect.height > 0 && editor.insetBy(dx: -0.5, dy: 0).contains(CGPoint(x: rect.midX, y: rect.midY))
            }
            let last = text.utf16.count
            XCTAssertEqual(screen.field?[13], .string(text))
            XCTAssertTrue(screen.view.focusField(id: "t", selectAll: true))
            screen.view.automationKey("delete")
            for character in text { screen.type(String(character)) }
            XCTAssertTrue(isVisible(last) && !isVisible(0), "the end of \(text) is shown while it is typed")
            screen.command(#selector(NSResponder.moveToBeginningOfDocument(_:)))
            XCTAssertTrue(isVisible(0), text)
            screen.command(#selector(NSResponder.moveToEndOfDocumentAndModifySelection(_:)))
            XCTAssertTrue(isVisible(last), text)
            screen.view.automationKey("delete")
            XCTAssertEqual(input.selectedRange(), NSRange(location: 0, length: 0), text)
        }
    }
}
