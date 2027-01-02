import AppKit
import XCTest
import LoomCompiler
import LoomCore
@testable import LoomUI

final class SearchTests: XCTestCase {
    private static let source = """
    state q = ""
    state hint = "Search"
    state locked = false
    state loading = false
    state shown = true
    state seen = []
    state events = []
    ZStack(alignment: .topLeading) {
        if shown {
            SearchField(hint, text: $q, loading: loading).id("q").disabled(locked).frame(width: 300, height: 30).margin(leading: 20, top: 30)
                .onChange { seen = seen + [newValue] }.onFocus { events = events + [[focused, responder]] }
        }
    }.frame(width: 400, height: 100)
    """

    private struct Screen {
        let window: NSWindow, view: LoomMacPageView
        var input: LoomMacPageView { view }
        var responds: Bool { window.firstResponder === view && view.focusedFieldId != nil }
        var frame: CGRect { view.element(id: "q").map(view.rect) ?? .zero }

        func value(_ name: String) -> Value? { view.updateNow(); return view.runtime.value(of: name) }

        func set(_ name: String, _ value: Value) { view.runtime.set(name, value); view.updateNow() }

        @discardableResult
        func command(_ selector: Selector) -> Bool {
            defer { view.updateNow() }
            return view.runCommand(selector, sender: nil)
        }

        func type(_ text: String) { input.insertText(text, replacementRange: input.selectedRange()); view.updateNow() }

        func mark(_ text: String) {
            input.setMarkedText(text, selectedRange: NSRange(location: (text as NSString).length, length: 0), replacementRange: NSRange(location: NSNotFound, length: 0))
            view.updateNow()
        }

        func send(_ type: NSEvent.EventType, _ x: CGFloat) {
            let point = CGPoint(x: frame.minX + x, y: frame.midY)
            let event = NSEvent.mouseEvent(with: type, location: view.convert(point, to: nil), modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: window.windowNumber,
                                           context: nil, eventNumber: 1, clickCount: 1, pressure: type == .leftMouseDown ? 1 : 0)!
            if type == .leftMouseDown { view.mouseDown(with: event) } else { view.mouseUp(with: event) }
            view.updateNow()
        }

        func click(_ x: CGFloat) { send(.leftMouseDown, x); send(.leftMouseUp, x) }

        var spoken: LoomAccessibilityElement? { view.accessibilityChildren()?.compactMap { $0 as? LoomAccessibilityElement }.first }
    }

    private let magnifier: CGFloat = 18, cross: CGFloat = 282

    private func make(_ source: String = SearchTests.source) throws -> Screen {
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 400, height: 100))
        let view = openPage(document: try Document(data: LoomCompiler.compile(source).encoded()), frame: CGRect(x: 0, y: 0, width: 400, height: 100), trust: .app)
        window.contentView = view
        view.updateNow()
        addTeardownBlock { window.close() }
        return Screen(window: window, view: view)
    }

    private func focused(_ source: String = SearchTests.source) throws -> Screen {
        let screen = try make(source)
        XCTAssertTrue(screen.view.focusField(id: "q"))
        screen.view.updateNow()
        return screen
    }

    private let escape = #selector(NSResponder.cancelOperation(_:)), enter = #selector(NSResponder.insertNewline(_:))

    func testVisualSearchSelectionAndComposedCharacters() throws {
        let screen = try focused(), input = screen.input
        screen.type("שָׁלוֹם")
        let first = ("שָׁלוֹם" as NSString).rangeOfComposedCharacterSequence(at: 0)
        screen.command(#selector(NSResponder.moveToBeginningOfDocument(_:)))
        func move(_ selector: Selector) { XCTAssertTrue(screen.command(selector)) }
        move(#selector(NSResponder.moveLeftAndModifySelection(_:)))
        XCTAssertEqual(input.selectedRange(), first)
        move(#selector(NSResponder.moveLeftAndModifySelection(_:)))
        XCTAssertGreaterThan(input.selectedRange().length, first.length)
        move(#selector(NSResponder.moveRightAndModifySelection(_:)))
        XCTAssertEqual(input.selectedRange(), first)
        move(#selector(NSResponder.moveRight(_:)))
        XCTAssertEqual(input.selectedRange(), NSRange(location: 0, length: 0))
        move(#selector(NSResponder.moveLeft(_:)))
        XCTAssertEqual(input.selectedRange().location, first.length)
        screen.command(#selector(NSText.selectAll(_:)))
        screen.type("abc אבג def")
        screen.command(#selector(NSResponder.moveToBeginningOfDocument(_:)))
        var stops = [0]
        for _ in 0..<"abc אבג def".utf16.count {
            move(#selector(NSResponder.moveRight(_:)))
            stops.append(input.selectedRange().location)
        }
        XCTAssertEqual(stops.last, "abc אבג def".utf16.count)
        XCTAssertTrue(zip(stops, stops.dropFirst()).contains(where: { $0 > $1 }))
        screen.command(#selector(NSText.selectAll(_:)))
        screen.type("abc")
        XCTAssertTrue(screen.command(#selector(NSResponder.moveLeft(_:))))
    }

    func testHostPrimaryPointerCanConsumeControlClickBeforeTheDefaultMenu() throws {
        let document = try Document(data: LoomCompiler.compile("""
        Rect().frame(width: 80, height: 30).fill(.text).onMenu { emit("menu") }
        """).encoded())
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 400, height: 100))
        defer { window.close() }
        let view = openPage(document: document, frame: CGRect(x: 0, y: 0, width: 80, height: 30))
        window.contentView = view
        view.updateNow()
        var events: [String] = []
        view.onEmit = { action, _ in events.append(action) }
        let point = CGPoint(x: 20, y: 15)

        func controlClick() throws {
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseDragged, .leftMouseUp] {
                let event = try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(point, to: nil), modifierFlags: [.control],
                                                            timestamp: 0, windowNumber: window.windowNumber, context: nil,
                                                            eventNumber: 1, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1))
                switch type {
                case .leftMouseDown: view.mouseDown(with: event)
                case .leftMouseDragged: view.mouseDragged(with: event)
                default: view.mouseUp(with: event)
                }
            }
        }

        try controlClick()
        XCTAssertEqual(events, ["menu"])
        view.onHostPrimaryPointer = { _, _ in false }
        try controlClick()
        XCTAssertEqual(events, ["menu", "menu"])
        var intercepted: [NSEvent.EventType] = []
        view.onHostPrimaryPointer = { event, location in
            XCTAssertTrue(event.modifierFlags.contains(.control))
            XCTAssertEqual(location, point)
            intercepted.append(event.type)
            return true
        }
        try controlClick()
        XCTAssertEqual(events, ["menu", "menu"])
        XCTAssertEqual(intercepted, [.leftMouseDown, .leftMouseDragged, .leftMouseUp])
    }

    func testSearchUsesThePageAsItsOnlyInputWhenOpened() throws {
        let screen = try make()
        XCTAssertFalse(screen.responds)
        XCTAssertTrue(screen.view.subviews.isEmpty)
        XCTAssertTrue(screen.view.focusField(id: "q"))
        screen.view.updateNow()
        XCTAssertTrue(screen.responds)
        XCTAssertEqual(screen.spoken?.accessibilityLabel(), "Search")
        let bounds = try XCTUnwrap(screen.view.pageRect(id: "q"))
        screen.type("a")
        XCTAssertEqual(screen.spoken?.accessibilityValue() as? String, "a")
        XCTAssertEqual(screen.view.pageRect(id: "q"), bounds)
    }

    func testComposedTextReachesTheDocumentUntilItIsCancelledOrCommitted() throws {
        let screen = try focused()
        screen.mark("ni")
        XCTAssertTrue(screen.input.hasMarkedText())
        XCTAssertEqual(screen.value("q"), .string("ni"))
        XCTAssertTrue(screen.command(escape))
        screen.mark("")
        XCTAssertEqual(screen.value("q"), .string(""))
        XCTAssertEqual(screen.spoken?.accessibilityLabel(), "Search")
        screen.mark("ka")
        screen.input.insertText("か", replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertFalse(screen.input.hasMarkedText())
        XCTAssertEqual(screen.value("q"), .string("か"))
        XCTAssertTrue(screen.responds)
    }

    func testEscapeClearsAndClosesAndReturnKeepsTheQuery() throws {
        let screen = try focused()
        screen.type("x")
        XCTAssertTrue(screen.command(enter))
        XCTAssertEqual(screen.value("q"), .string("x"))
        XCTAssertTrue(screen.responds)
        XCTAssertTrue(screen.command(escape))
        XCTAssertEqual(screen.value("q"), .string(""))
        XCTAssertFalse(screen.responds)
    }

    func testNewlinesAndALeadingBlankAreRejected() throws {
        let screen = try focused()
        for text in ["\n", " "] {
            screen.type(text)
            XCTAssertEqual(screen.value("q"), .string(""), text.debugDescription)
        }
        XCTAssertEqual(screen.value("seen"), .list([]))
        for text in ["a", " ", "b"] { screen.type(text) }
        XCTAssertEqual(screen.value("q"), .string("a b"))
    }

    func testPressesOpenTheFieldClearTheQueryAndCloseIt() throws {
        let screen = try make()
        screen.click(150)
        XCTAssertTrue(screen.responds)
        screen.type("bridge")
        XCTAssertEqual(screen.value("q"), .string("bridge"))
        screen.click(cross)
        XCTAssertEqual(screen.value("q"), .string(""))
        XCTAssertTrue(screen.responds)
        screen.type("abc")
        screen.set("loading", .bool(true))
        screen.click(cross)
        XCTAssertEqual(screen.value("q")?.asString, "")
        screen.set("loading", .bool(false))
        screen.click(cross)
        XCTAssertFalse(screen.responds)
    }

    func testTheDocumentHearsTheQueryAndTheKeyboard() throws {
        let screen = try focused()
        for text in ["h", "i", " "] { screen.type(text) }
        XCTAssertTrue(screen.window.makeFirstResponder(nil))
        XCTAssertEqual(screen.value("seen"), .list([.string("h"), .string("hi")]))
        XCTAssertEqual(screen.value("events"), .list([.list([.bool(true), .bool(true)]), .list([.bool(true), .bool(false)])]))
        screen.click(cross)
        screen.click(cross)
        XCTAssertEqual(screen.value("events"), .list([.list([.bool(true), .bool(true)]), .list([.bool(true), .bool(false)]), .list([.bool(false), .bool(false)])]))
    }

    func testResigningClosesOnlyAnEmptyField() throws {
        let screen = try make()
        XCTAssertTrue(screen.view.focusField(id: "q"))
        XCTAssertTrue(screen.responds)
        screen.window.makeFirstResponder(nil)
        XCTAssertFalse(screen.responds)
        XCTAssertTrue(screen.view.focusField(id: "q"))
        screen.type("q")
        screen.window.makeFirstResponder(nil)
        XCTAssertEqual(screen.value("q"), .string("q"))
        XCTAssertFalse(screen.responds)
    }

    func testAFieldThatGaveTheKeyboardAwayDoesNotTakeItBackWhileThePageIsBusy() throws {
        let screen = try focused()
        screen.view.runtime.set("loading", .bool(true))
        XCTAssertTrue(screen.window.makeFirstResponder(nil))
        screen.view.updateNow()
        XCTAssertFalse(screen.responds)
        screen.set("hint", .string("Find"))
        XCTAssertFalse(screen.responds)
        screen.click(150)
        XCTAssertTrue(screen.responds)
    }

    func testClickingTheMagnifierRefocusesANonemptyField() throws {
        let screen = try focused()
        screen.type("bridge")
        let other = NSTextView(frame: NSRect(x: 0, y: 0, width: 100, height: 24))
        screen.view.addSubview(other)
        XCTAssertTrue(screen.window.makeFirstResponder(other))
        XCTAssertFalse(screen.responds)
        screen.click(magnifier)
        XCTAssertTrue(screen.responds)
        XCTAssertEqual(screen.value("q")?.asString, "bridge")
        XCTAssertTrue(screen.window.makeFirstResponder(other))
        screen.click(cross)
        XCTAssertEqual(screen.value("q")?.asString, "")
    }

    func testTheWheelOverAFieldScrollsThePage() throws {
        let screen = try make("""
        state q = ""
        Scroll { VStack(spacing: 0) { SearchField("Search", text: $q).id("q").frame(height: 30); Rect().frame(height: 400) } }.id("list").frame(width: 400, height: 100)
        """)
        screen.view.scrollWheel(with: wheel(dy: -20), at: CGPoint(x: screen.frame.midX, y: screen.frame.midY))
        XCTAssertEqual(try XCTUnwrap(screen.view.element(id: "list")).scrollOffset.y, 20)
    }

    func testVoiceOverReadsOneSearchFieldBeforeAndAfterOpening() throws {
        let screen = try make(), field = try XCTUnwrap(screen.spoken)
        XCTAssertEqual(field.accessibilityRole(), .textField)
        XCTAssertEqual(field.accessibilitySubrole(), .searchField)
        XCTAssertEqual(field.accessibilityLabel(), "Search")
        XCTAssertTrue(field.accessibilityParent() as AnyObject? === screen.view)
        XCTAssertTrue(field.accessibilityPerformPress())
        screen.view.updateNow()
        XCTAssertTrue(screen.responds)
        XCTAssertEqual(screen.view.accessibilityChildren()?.count, 1)
        XCTAssertEqual(screen.spoken?.accessibilityRole(), .textField)
        XCTAssertEqual(screen.spoken?.accessibilitySubrole(), .searchField)
        XCTAssertEqual(screen.spoken?.accessibilityLabel(), "Search")
        screen.command(escape)
        let next = try XCTUnwrap(screen.spoken)
        next.setAccessibilityFocused(true)
        screen.view.updateNow()
        XCTAssertTrue(screen.responds)
    }

    func testTheSpokenLabelFollowsThePlaceholder() throws {
        let screen = try make()
        screen.set("hint", .string("Suche"))
        XCTAssertEqual(screen.spoken?.accessibilityLabel(), "Suche")
    }

    func testSettingTheValueThroughAccessibilityRunsTheSearchWithNewlinesAsSpaces() throws {
        let screen = try make(), field = try XCTUnwrap(screen.spoken)
        XCTAssertTrue(field.isAccessibilitySelectorAllowed(#selector(NSAccessibilityElement.setAccessibilityValue(_:))))
        field.setAccessibilityValue("folders")
        XCTAssertEqual(screen.value("q"), .string("folders"))
        XCTAssertTrue(screen.responds)
        let input = try XCTUnwrap(screen.spoken)
        input.setAccessibilityValue("pass\ncode")
        XCTAssertEqual(screen.value("q"), .string("pass code"))
        input.setAccessibilityValue("lock")
        XCTAssertEqual(screen.value("q"), .string("lock"))
        field.setAccessibilityValue(NSAttributedString(string: "a\nb\n"))
        XCTAssertEqual(screen.value("q"), .string("a b"))
    }

    func testSettingTheValueOnAnUnfocusedInputRunsTheSearch() throws {
        let screen = try make()
        XCTAssertFalse(screen.responds)
        screen.spoken?.setAccessibilityValue("pass\ncode")
        XCTAssertEqual(screen.value("q"), .string("pass code"))
        XCTAssertEqual(screen.value("seen"), .list([.string("pass code")]))
        screen.window.makeFirstResponder(nil)
        XCTAssertFalse(screen.responds)
        XCTAssertEqual(screen.value("q"), .string("pass code"))
    }

    func testCopyCutAndPasteKeepTheQueryOnOneLine() throws {
        var copies: [String] = []
        let screen = try focused(), input = screen.input
        screen.type("abcd")
        screen.command(#selector(NSResponder.moveToBeginningOfDocument(_:)))
        screen.command(#selector(NSResponder.moveRight(_:)))
        for _ in 0..<2 { screen.command(#selector(NSResponder.moveRightAndModifySelection(_:))) }
        XCTAssertNotNil(input.session.input([.int(11), .string(""), .string("copy:"), .int(0)], surface: input.surface, editor: input.editing?.id, copies: { copies.append($0) }))
        XCTAssertEqual(copies, ["bc"])
        for (text, query) in [("x\ny", "ax yd"), ("one\r\ntwo", "ax yone twod")] {
            XCTAssertTrue(input.command("paste:") { text })
            XCTAssertEqual(screen.value("q"), .string(query))
            XCTAssertEqual(input.selectedRange(), NSRange(location: (query as NSString).length - 1, length: 0))
        }
        screen.command(#selector(NSText.selectAll(_:)))
        XCTAssertNotNil(input.session.input([.int(11), .string(""), .string("cut:"), .int(0)], surface: input.surface, editor: input.editing?.id, copies: { copies.append($0) }))
        XCTAssertEqual(copies, ["bc", "ax yone twod"])
        XCTAssertEqual(screen.value("q"), .string(""))
        XCTAssertTrue(screen.responds)
    }

    func testTheMenuOfTheTextViewEditsTheQuery() throws {
        let screen = try focused()
        screen.type("abc")
        screen.command(#selector(NSText.selectAll(_:)))
        let point = CGPoint(x: screen.frame.minX + 40, y: screen.frame.midY)
        let event = try XCTUnwrap(NSEvent.mouseEvent(with: .rightMouseDown, location: screen.view.convert(point, to: nil), modifierFlags: [], timestamp: 0, windowNumber: screen.window.windowNumber,
                                                    context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
        XCTAssertTrue(screen.view.hitTest(point) === screen.input)
        let actions = try XCTUnwrap(screen.input.menu(for: event)).items.compactMap(\.action)
        for action in [#selector(NSText.cut(_:)), #selector(NSText.copy(_:)), #selector(NSText.paste(_:))] { XCTAssertTrue(actions.contains(action), action.description) }
    }

    func testDisablingSearchEndsEditingAndPreservesTheQueryUntilReenabled() throws {
        let screen = try make()
        screen.set("locked", .bool(true))
        screen.click(magnifier)
        XCTAssertFalse(screen.responds)
        let field = try XCTUnwrap(screen.spoken)
        XCTAssertFalse(field.isAccessibilityEnabled())
        _ = field.accessibilityPerformPress()
        field.setAccessibilityValue("ignored")
        XCTAssertEqual(screen.value("q"), .string(""))
        XCTAssertFalse(screen.responds)

        screen.set("locked", .bool(false))
        screen.click(magnifier)
        XCTAssertTrue(screen.responds)
        screen.type("bridge")
        screen.set("locked", .bool(true))
        XCTAssertFalse(screen.responds)
        XCTAssertFalse(screen.view.focusField(id: "q"))
        for x in [magnifier, cross] { screen.click(x) }
        XCTAssertFalse(screen.responds)
        XCTAssertEqual(screen.value("q"), .string("bridge"))

        screen.set("locked", .bool(false))
        screen.click(magnifier)
        XCTAssertTrue(screen.responds)
    }

    func testDisablingSearchFinishesCompositionWithAMatchingBinding() throws {
        let screen = try focused(), input = screen.input
        screen.type("a")
        screen.mark("k")
        XCTAssertTrue(input.hasMarkedText())
        screen.set("locked", .bool(true))
        XCTAssertFalse(input.hasMarkedText())
        XCTAssertTrue(screen.value("q")?.asString?.hasPrefix("a") == true)
        XCTAssertEqual(screen.spoken?.accessibilityValue() as? String, screen.value("q")?.asString)
    }

    func testDisablingSearchCancelsAPressEvenIfReenabledBeforeRelease() throws {
        let screen = try make()
        screen.send(.leftMouseDown, 150)
        for locked in [true, false] { screen.set("locked", .bool(locked)) }
        screen.send(.leftMouseUp, 150)
        XCTAssertFalse(screen.responds)
    }

    func testRemovingAFieldClosesTheEmptySearchAndDropsAccessibility() throws {
        let screen = try focused()
        XCTAssertTrue(screen.responds)
        screen.set("shown", .bool(false))
        XCTAssertNil(screen.spoken)
        XCTAssertFalse(screen.responds)
        screen.set("shown", .bool(true))
        XCTAssertFalse(screen.responds)
    }


    func testTabLeavesSearchAndTokenFieldsInDocumentOrder() throws {
        let screen = try make("""
        state q = ""
        state names = ""
        VStack {
            Button("Before") { }.id("before")
            SearchField("Search", text: $q).id("search")
            TokenField("Add", text: $names, tokens: []).id("tokens")
            Button("After") { }.id("after")
        }
        """)
        let (window, view) = (screen.window, screen.view)
        func press(_ selector: Selector, typing text: String = "") throws {
            let editor = try XCTUnwrap(window.firstResponder as? LoomMacPageView)
            if !text.isEmpty { editor.insertText(text, replacementRange: editor.selectedRange()) }
            editor.runCommand(selector, sender: nil)
            view.updateNow()
        }
        XCTAssertTrue(view.focusField(id: "search"))
        try press(#selector(NSResponder.insertTab(_:)), typing: "a")
        XCTAssertEqual(view.runtime.value(of: "q")?.asString, "a")
        XCTAssertEqual(view.focusedFieldId, "tokens")
        try press(#selector(NSResponder.insertTab(_:)), typing: "b")
        XCTAssertEqual(view.runtime.value(of: "names"), .string("b"))
        XCTAssertEqual((view.accessibilityFocusedUIElement as? LoomAccessibilityElement)?.accessibilityLabel(), "After")
        XCTAssertTrue(view.focusField(id: "tokens"))
        try press(#selector(NSResponder.insertBacktab(_:)))
        XCTAssertEqual(view.focusedFieldId, "search")
        try press(#selector(NSResponder.insertBacktab(_:)))
        XCTAssertEqual((view.accessibilityFocusedUIElement as? LoomAccessibilityElement)?.accessibilityLabel(), "Before")
    }
}
