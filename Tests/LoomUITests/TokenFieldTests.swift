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
        let window: NSWindow, view: LoomView, field: LoomTokenFieldControl
        var input: NSTextView { field.input }
        var responds: Bool { window.firstResponder === input }
        var chosen: [Int64] { field.state.people.filter(\.chosen).map(\.id) }

        func value(_ name: String) -> Value? { view.updateNow(); return view.runtime.value(of: name) }

        func set(_ name: String, _ value: Value) { view.runtime.set(name, value); view.updateNow() }

        func command(_ selector: Selector) { input.doCommand(by: selector); view.updateNow() }

        func type(_ text: String) { input.insertText(text, replacementRange: input.selectedRange()); view.updateNow() }

        func mark(_ text: String) {
            input.setMarkedText(text, selectedRange: NSRange(location: (text as NSString).length, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
            view.updateNow()
        }

        func chip(_ id: Int64, id name: String = "t") throws -> CGRect { try XCTUnwrap(view.tokenRect(try XCTUnwrap(view.element(id: name)), token: id)) }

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

        func wheel(_ dy: Int32, at point: CGPoint) {
            let cg = CGEvent(scrollWheelEvent2Source: nil, units: .pixel, wheelCount: 2, wheel1: dy, wheel2: 0, wheel3: 0)!
            let screen = window.convertPoint(toScreen: view.convert(point, to: nil))
            cg.location = CGPoint(x: screen.x, y: NSScreen.screens[0].frame.maxY - screen.y)
            view.scrollWheel(with: NSEvent(cgEvent: cg)!)
            view.updateNow()
        }

        var people: [LoomTokenAccessibility] { view.accessibilityChildren()?.compactMap { $0 as? LoomTokenAccessibility } ?? [] }
    }

    private func make(_ source: String = TokenFieldTests.source, size: CGSize = CGSize(width: 400, height: 200), theme: LoomTheme = .light) throws -> Screen {
        let window = makeWindow(frame: NSRect(origin: .zero, size: size))
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: theme, localize: { $0 }), frame: NSRect(origin: .zero, size: size), trust: .app)
        window.contentView = view
        view.updateNow()
        addTeardownBlock { window.close() }
        let element = try XCTUnwrap(view.element(id: "t"))
        return Screen(window: window, view: view, field: try XCTUnwrap(view.nativeControl(for: element) as? LoomTokenFieldControl))
    }

    private func focused(_ source: String = TokenFieldTests.source) throws -> Screen {
        let screen = try make(source)
        XCTAssertTrue(screen.window.makeFirstResponder(screen.input))
        return screen
    }

    private let left = #selector(NSResponder.moveLeft(_:)), right = #selector(NSResponder.moveRight(_:))
    private let delete = #selector(NSResponder.deleteBackward(_:)), enter = #selector(NSResponder.insertNewline(_:))

    func testOnlyTheNativeInputIsHostedAtTheEditorRectangle() throws {
        let screen = try make()
        let element = try XCTUnwrap(screen.view.element(id: "t"))
        XCTAssertEqual(screen.view.subviews, [screen.input])
        XCTAssertEqual(screen.input.frame, screen.field.state.editor.offsetBy(dx: element.frame.minX, dy: element.frame.minY))
        XCTAssertEqual(screen.input.font, NSFont.systemFont(ofSize: 13))
        XCTAssertEqual(screen.input.accessibilityLabel(), "Find")
        XCTAssertNil(screen.input.layer?.mask)
        XCTAssertFalse(screen.responds)
        XCTAssertNil(screen.input.accessibilityPlaceholderValue(), "the chips take the place of the placeholder")
        screen.set("toks", .list([]))
        XCTAssertEqual(screen.input.accessibilityPlaceholderValue(), "Find")
        XCTAssertEqual(screen.input.frame.size, CGSize(width: 330, height: 16))
    }

    func testTypedTextReachesTheDocumentAndTheDocumentTextReachesTheInput() throws {
        let screen = try focused()
        screen.type("hello")
        XCTAssertEqual(screen.value("q"), .string("hello"))
        XCTAssertEqual(screen.value("seen"), .string("hello"))
        screen.set("q", .string("abc"))
        XCTAssertEqual(screen.input.string, "abc")
        XCTAssertEqual(screen.input.selectedRange(), NSRange(location: 3, length: 0))
        XCTAssertEqual(screen.value("seen"), .string("hello"))
    }

    func testOnlyLineBreaksLeaveTheTextAsItIs() throws {
        let screen = try focused()
        screen.type("hello world")
        screen.input.setSelectedRange(NSRange(location: 0, length: 5))
        screen.type("\n")
        XCTAssertEqual(screen.input.string, "hello world")
        screen.type("a\nb")
        XCTAssertEqual(screen.input.string, "a b world")
        XCTAssertEqual(screen.value("q"), .string("a b world"))
    }

    func testMarkedTextIsSentWhileItIsComposedCancelledAndCommitted() throws {
        let screen = try focused()
        screen.mark("nih")
        XCTAssertTrue(screen.input.hasMarkedText())
        XCTAssertEqual(screen.value("q"), .string("nih"))
        XCTAssertNil(screen.input.accessibilityPlaceholderValue())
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
        XCTAssertEqual(screen.input.string, "abc")
        screen.input.selectAll(nil)
        screen.command(delete)
        XCTAssertEqual(screen.input.string, "")
        XCTAssertEqual(screen.value("q"), .string(""))
        XCTAssertEqual(screen.chosen, [])
    }

    func testDeleteAtTheStartOfTextWithMarkedCharactersStaysInTheInput() throws {
        let screen = try focused()
        screen.mark("ni")
        screen.input.setSelectedRange(NSRange(location: 0, length: 0))
        XCTAssertFalse(screen.field.textView(screen.input, doCommandBy: delete))
        XCTAssertEqual(screen.chosen, [])
    }

    func testTheLeftArrowMovesIntoRightToLeftText() throws {
        let screen = try focused()
        screen.type("שלום")
        screen.input.setSelectedRange(NSRange(location: 0, length: 0))
        screen.command(left)
        XCTAssertEqual(screen.input.selectedRange(), NSRange(location: 1, length: 0))
        XCTAssertEqual(screen.chosen, [])
    }

    func testAClickOnAChipWhileTheInputRespondsChoosesItAndKeepsTheInput() throws {
        let screen = try focused()
        screen.type("zz")
        try screen.clickTitle(1)
        XCTAssertTrue(screen.responds)
        XCTAssertTrue(screen.field.state.focused)
        XCTAssertEqual(screen.chosen, [1])
        XCTAssertEqual(screen.input.string, "zz")
        try screen.clickClear(2)
        XCTAssertEqual(screen.value("removed"), .int(2))
        XCTAssertTrue(screen.responds)
    }

    func testAClickOnAChipFocusesTheFieldSoDeleteRemovesThePerson() throws {
        let screen = try make()
        XCTAssertTrue(screen.window.makeFirstResponder(screen.view))
        let chip = try screen.chip(2)
        XCTAssertFalse(screen.view.acceptsFirstMouse(for: screen.event(.leftMouseDown, CGPoint(x: chip.midX, y: chip.midY))))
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
        let second = try XCTUnwrap(screen.view.nativeControl(for: try XCTUnwrap(screen.view.element(id: "u"))) as? LoomTokenFieldControl)
        XCTAssertTrue(screen.window.makeFirstResponder(screen.input))
        XCTAssertTrue(screen.field.state.focused)
        XCTAssertEqual(screen.value("log"), .string("a+"))
        XCTAssertTrue(screen.window.makeFirstResponder(second.input))
        screen.view.updateNow()
        XCTAssertTrue(screen.window.firstResponder === second.input)
        XCTAssertEqual(screen.value("log"), .string("a+a-b+"))
        second.input.doCommand(by: #selector(NSResponder.insertBacktab(_:)))
        screen.view.updateNow()
        XCTAssertTrue(screen.responds)
        screen.window.makeFirstResponder(nil)
        screen.view.updateNow()
        XCTAssertFalse(screen.field.state.focused)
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
        XCTAssertFalse(screen.input.isSelectable)
        try screen.clickClear(2)
        XCTAssertFalse(screen.field.textView(screen.input, doCommandBy: delete))
        XCTAssertFalse(screen.responds)
        XCTAssertEqual(screen.value("removed"), .int(0))
        XCTAssertEqual(screen.people.first?.accessibilityPerformPress(), false)
        screen.set("locked", .bool(false))
        XCTAssertTrue(screen.input.isEditable)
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
        XCTAssertTrue(screen.field.state.scrolls)
        XCTAssertEqual(shown, screen.window.convertToScreen(screen.view.convert(try screen.chip(1), to: nil)))
        XCTAssertEqual((screen.view.accessibilityHitTest(CGPoint(x: shown.midX, y: shown.midY)) as? NSAccessibilityElement)?.accessibilityLabel(), "Person number 1")
        XCTAssertGreaterThan(screen.input.frame.minY, field.maxY - 16)
        XCTAssertNotNil(screen.input.layer?.mask)
        let point = CGPoint(x: field.minX + 20, y: field.minY + 20)
        XCTAssertTrue(screen.view.tokenField(at: point) === screen.field)
        XCTAssertNil(screen.view.tokenField(at: CGPoint(x: point.x, y: field.maxY + 20)))
        screen.wheel(-400, at: point)
        XCTAssertEqual(first.accessibilityFrame(), .zero)
        XCTAssertNil(screen.view.tokenRect(try XCTUnwrap(screen.view.element(id: "t")), token: 1))
        XCTAssertLessThanOrEqual(screen.input.frame.maxY, field.maxY)
        XCTAssertNil(screen.input.layer?.mask)
        screen.wheel(400, at: point)
        XCTAssertEqual(first.accessibilityFrame(), shown)
        XCTAssertNotNil(screen.input.layer?.mask)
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
        XCTAssertTrue(screen.view.accessibilityChildren()?.contains { ($0 as AnyObject) === screen.input } == true)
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
        XCTAssertNil(screen.input.superview)
        XCTAssertEqual(screen.view.tokenFieldControls, 0)
        XCTAssertEqual(people[0].accessibilityFrame(), .zero)
    }

    func testTextLongerThanTheFieldScrollsWithTheCaret() throws {
        for text in ["a search for many people with long names", "חיפוש אחר אנשים רבים עם שמות ארוכים מאוד"] {
            let screen = try make("""
            state q = "\(text)"
            VStack(spacing: 0, alignment: .leading) { TokenField("Find", text: $q, tokens: [["id": 1, "title": "Alice"]]).id("t").frame(width: 220); Spacer() }
            """)
            let input = screen.input, manager = try XCTUnwrap(input.layoutManager), container = try XCTUnwrap(input.textContainer)
            func isVisible(_ character: Int) -> Bool {
                manager.ensureLayout(for: container)
                let glyph = manager.glyphIndexForCharacter(at: character)
                guard NSLocationInRange(glyph, manager.glyphRange(for: container)) else { return false }
                let rect = manager.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: container).offsetBy(dx: input.textContainerOrigin.x, dy: 0)
                return rect.minX >= -0.5 && rect.maxX <= input.bounds.width + 0.5
            }
            let last = text.utf16.count - 1
            XCTAssertTrue(isVisible(0) && !isVisible(last), "a field without focus shows the start of \(text)")
            screen.window.makeFirstResponder(input)
            input.selectAll(nil)
            screen.command(delete)
            for character in text { screen.type(String(character)) }
            XCTAssertTrue(isVisible(last) && !isVisible(0), "the end of \(text) is shown while it is typed")
            screen.command(#selector(NSResponder.moveToBeginningOfDocument(_:)))
            XCTAssertTrue(isVisible(0), text)
            screen.command(#selector(NSResponder.moveToEndOfDocumentAndModifySelection(_:)))
            XCTAssertTrue(isVisible(last), text)
            screen.command(delete)
            XCTAssertEqual(input.textContainerOrigin.x, 0, text)
        }
    }
}
