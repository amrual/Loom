@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class SearchFieldTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 300, height: 30) }
    private let text = CGPoint(x: 100, y: 15), button = CGPoint(x: 282, y: 15)

    private func click(_ screen: Screen, _ down: CGPoint, releasedAt up: CGPoint? = nil) {
        screen.click(down, to: up ?? down)
        time += 1
        screen.frame(size, scale: 1, time: time)
    }

    private func openSearch(_ source: String) throws -> Screen {
        let screen = try open(source)
        click(screen, text)
        return screen
    }

    private func type(_ screen: Screen, _ text: String) {
        for character in text {
            screen.type(String(character))
            screen.frame(size, scale: 1, time: 0)
        }
    }

    private func value(_ screen: Screen) -> String? {
        events = []
        screen.send("read")
        return events.last
    }

    private static let unbound = """
    VStack { SearchField("Search").onChange { emit("change", newValue) } }
    """

    private static func bound(_ query: String, _ options: String = "", chrome: Bool = true) -> String {
        """
        state query = "\(query)"
        on read() { emit("query", query) }
        VStack { SearchField("Search", text: $query, chrome: \(chrome))\(options) }
        """
    }

    func testThemeIconsTintOnlyTheMagnifierAndTokenClearButton() throws {
        let folder = try temporaryFolder()
        func icon(_ name: String, _ color: String) throws {
            let svg = "<svg width=\"16\" height=\"16\" viewBox=\"0 0 16 16\"><path d=\"M0 0H16V16H0Z\" fill=\"\(color)\"/></svg>"
            try Data(svg.utf8).write(to: folder.appendingPathComponent(name + ".svg"))
        }
        func shot(_ field: String) throws -> Data {
            let page = folder.appendingPathComponent("page.loom"), file = folder.appendingPathComponent("shot.png")
            try Data("state query = \"a\"\nVStack { \(field).frame(width: 300, height: 30) }".utf8).write(to: page)
            let options = try Options([page.path, "--icons", folder.path, "--size", "300x30", "--shot", file.path])
            XCTAssertTrue(try runLed(Screen(options), options))
            return try Data(contentsOf: file)
        }
        let search = "SearchField(\"Find\", text: $query)", tinted = search + ".tint(.red)"
        let tokens = "TokenField(\"Find\", text: $query, tokens: [[\"id\": 1, \"title\": \"One\"]])"
        let plain = try shot(search), token = try shot(tokens)
        try icon("searchField", "#00ff00")
        let green = try shot(search), red = try shot(tinted)
        XCTAssertNotEqual(green, plain)
        try icon("searchField", "#0000ff")
        XCTAssertNotEqual(try shot(search), green)
        XCTAssertEqual(try shot(tinted), red)
        try icon("searchClear", "#00ff00")
        let clear = try shot(tinted), chip = try shot(tokens)
        XCTAssertNotEqual(clear, red)
        XCTAssertNotEqual(chip, token)
        try icon("searchClear", "#0000ff")
        XCTAssertNotEqual(try shot(tinted), clear)
        XCTAssertEqual(try shot(tokens), chip)
    }

    func testSpacesAroundTheQueryStayOutOfTheValue() throws {
        let screen = try openSearch(Self.unbound)
        type(screen, " new york ")
        XCTAssertEqual(events, ["n", "ne", "new", "new y", "new yo", "new yor", "new york"].map { "change " + $0 })
        XCTAssertEqual(screen.accessNodes().first?.value, "new york ")
    }

    func testABoundQueryKeepsTheSpaceBeingTyped() throws {
        let screen = try openSearch(Self.bound(""))
        type(screen, "new ")
        XCTAssertEqual(value(screen), "query new")
        type(screen, "york")
        XCTAssertEqual(value(screen), "query new york")
    }

    func testReturningToSearchKeepsTheSpaceBeforeTheNextWord() throws {
        let screen = try openSearch(Self.bound("", ".id(\"search\")"))
        type(screen, "new ")
        screen.unfocus()
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(screen.accessNodes().first?.value, "new ")
        XCTAssertEqual(value(screen), "query new")
        XCTAssertTrue(screen.focus(on: "search"))
        screen.type("york")
        XCTAssertEqual(value(screen), "query new york")
    }

    func testAReplacementWhileAwayWinsOverTheDraft() throws {
        let screen = try openSearch(Self.bound("", ".id(\"search\")"))
        type(screen, "new ")
        screen.unfocus()
        screen.change(0) { $0.set("query", .string("other")) }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertTrue(screen.focus(on: "search"))
        XCTAssertEqual(screen.accessNodes().first?.value, "other")
    }

    func testUnboundSearchResumesWithoutReportingTheSameEditAgain() throws {
        let screen = try openSearch(Self.unbound)
        screen.type("hello")
        screen.unfocus()
        screen.frame(size, scale: 1, time: 0)
        click(screen, text)
        XCTAssertEqual(screen.accessNodes().first?.value, "hello")
        XCTAssertEqual(events, ["change hello"])
        screen.unfocus()
        click(screen, button)
        XCTAssertEqual(events, ["change hello", "change "])
        XCTAssertEqual(screen.accessNodes().first?.value, "")
    }

    func testEscapeClearsTheQueryAndEndsTheSearch() throws {
        let screen = try openSearch(Self.unbound)
        type(screen, "a")
        screen.key("escape", modifiers: 0)
        XCTAssertEqual(events, ["change a", "change "])
        XCTAssertFalse(screen.editing)
        click(screen, text)
        screen.key("escape", modifiers: 0)
        XCTAssertEqual(events, ["change a", "change "])
        XCTAssertFalse(screen.editing)
    }

    func testEscapeKeepsTheTextOfOtherFields() throws {
        let screen = try open("VStack { TextField(\"Name\").onChange { emit(\"change\", newValue) } }")
        click(screen, text)
        type(screen, "a ")
        screen.key("escape", modifiers: 0)
        XCTAssertEqual(events, ["change a", "change a "])
        XCTAssertFalse(screen.editing)
    }

    func testAccessibilityPressOpensSearchWithoutSubmittingIt() throws {
        let screen = try open(Self.bound("", ".onTap { emit(\"submit\") }"))
        let idle = try XCTUnwrap(screen.accessNodes().first)
        XCTAssertTrue(idle.allowed.contains(.press))
        screen.perform(idle, .press, value: .nan, text: "")
        let editing = try XCTUnwrap(screen.accessNodes().first)
        XCTAssertTrue(editing.focused)
        XCTAssertFalse(editing.allowed.contains(.press))
        XCTAssertTrue(events.isEmpty)
        screen.key("enter", modifiers: 0)
        XCTAssertEqual(events, ["submit"])
    }

    func testAccessibilityCannotPressAFieldThatBecameDisabled() throws {
        let screen = try open("state locked = false\n" + Self.bound("", ".disabled(locked).onTap { emit(\"submit\") }"))
        let idle = try XCTUnwrap(screen.accessNodes().first)
        screen.change(0) { $0.set("locked", .bool(true)) }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertFalse(try XCTUnwrap(screen.accessNodes().first).allowed.contains(.press))
        screen.perform(idle, .press, value: .nan, text: "")
        XCTAssertFalse(screen.editing)
        XCTAssertTrue(events.isEmpty)
    }

    func testTheClearButtonEmptiesTheQueryThenEndsTheSearch() throws {
        let screen = try open(Self.unbound)
        click(screen, button)
        XCTAssertTrue(screen.editing)
        type(screen, "a")
        click(screen, button, releasedAt: text)
        click(screen, text, releasedAt: button)
        XCTAssertEqual(events, ["change a"])
        click(screen, button)
        XCTAssertEqual(events, ["change a", "change "])
        XCTAssertTrue(screen.editing)
        click(screen, button)
        XCTAssertEqual(events, ["change a", "change "])
        XCTAssertFalse(screen.editing)
    }

    func testTheClearButtonLeavesAnIdleFieldIdle() throws {
        let screen = try open(Self.bound("cat"))
        click(screen, button)
        XCTAssertEqual(value(screen), "query ")
        XCTAssertFalse(screen.editing)
    }

    func testLeavingANonemptySearchGivesUpOnlyTheKeyboard() throws {
        let screen = try openSearch(Self.bound("cat", ".id(\"search\").onFocus { emit(\"focus\", focused, responder, focusedField) }"))
        screen.unfocus()
        screen.frame(size, scale: 1, time: 0)
        XCTAssertFalse(screen.editing)
        XCTAssertFalse(try XCTUnwrap(screen.accessNodes().first).focused)
        XCTAssertEqual(events, ["focus true true search", "focus true false "])
        click(screen, CGPoint(x: 18, y: 15))
        XCTAssertTrue(screen.editing)
        XCTAssertEqual(events.last, "focus true true search")
        screen.key("escape", modifiers: 0)
        XCTAssertEqual(events.last, "focus false false ")
    }

    func testClearingTheBindingClosesOnlyTheSearchWithoutAResponder() throws {
        let screen = try open("""
        state query = "cat"
        VStack {
            SearchField("First", text: $query).id("a").onFocus { emit("a", focused, responder) }
            SearchField("Second", text: $query).id("b").onFocus { emit("b", focused, responder) }
        }
        """)
        XCTAssertTrue(screen.focusInput(try XCTUnwrap(screen.element(withId: "a")), selectAll: false))
        screen.key("tab", modifiers: 0)
        XCTAssertEqual(events, ["a true true", "a true false", "b true true"])
        screen.change(0) { $0.set("query", .string("")) }
        screen.frame(size, scale: 1, time: 0)
        screen.frame(size, scale: 1, time: 1)
        XCTAssertEqual(events, ["a true true", "a true false", "b true true", "a false false"])
        XCTAssertEqual(screen.rustFieldElement?.style.id, "b")
        XCTAssertEqual(screen.accessNodes().filter(\.focused).map(\.value), [""])
    }

    func testClearingTheQueryWhileLeavingClosesTheSearchAtOnce() throws {
        for leave in [{ $0.endEditing() }, { $0.unfocus() }] as [(Screen) -> Void] {
            let screen = try openSearch("on leave() { query = \"\" }\n" + Self.bound("cat", ".onFocus { emit(\"focus\", focused, responder) }"))
            events = []
            screen.send("leave")
            leave(screen)
            screen.frame(size, scale: 1, time: 0)
            XCTAssertEqual(events, ["focus false false"])
            XCTAssertEqual(screen.accessNodes().first?.value, "")
        }
    }

    func testTheTextLeftInARowStaysInThatRow() throws {
        let screen = try openSearch("""
        ScrollView { List(spacing: 0) { for row in range(200) key row { SearchField("Search").frame(height: 30).accessibilityLabel(str(row)).onChange { emit("change", row, newValue) } } } }
        """)
        screen.type("cat")
        screen.unfocus()
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(screen.accessNodes().first { $0.role == .search }?.value, "cat")
        for turn in 1...150 {
            screen.scroll(text, dx: 0, dy: -20, precise: true)
            screen.frame(size, scale: 1, time: Double(turn))
            for node in screen.accessNodes() where node.role == .search {
                XCTAssertEqual(node.value, try XCTUnwrap(Int(node.label)) == 0 ? "cat" : "")
            }
        }
    }

    func testASecureSearchKeepsNoDraft() throws {
        let screen = try openSearch(Self.bound("", ".secure().id(\"search\").onFocus { emit(\"focus\", focused, responder) }"))
        type(screen, "pin ")
        let e = try XCTUnwrap(screen.input("search"))
        screen.unfocus()
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(screen.painter.texts.text(e), "pin")
        XCTAssertEqual(events.last, "focus true false")
    }

    func testADisabledFieldKeepsItsQuery() throws {
        let screen = try open(Self.bound("cat", ".disabled(true)"))
        click(screen, button)
        XCTAssertEqual(value(screen), "query cat")
    }

    func testDisablingSearchCancelsAPressEvenIfReenabledBeforeRelease() throws {
        let screen = try open("state locked = false\n" + Self.bound("cat", ".disabled(locked)"))
        screen.down(button, button: 0, clicks: 1, modifiers: 0)
        for locked in [true, false] {
            screen.change(0) { $0.set("locked", .bool(locked)) }
            screen.frame(size, scale: 1, time: 0)
        }
        screen.up(button, button: 0, clicks: 1, modifiers: 0)
        XCTAssertEqual(value(screen), "query cat")
        click(screen, button)
        XCTAssertEqual(value(screen), "query ")
    }

    func testTheTrailingPaddingClearsAFieldWithoutChrome() throws {
        let screen = try open(Self.bound("cat", ".padding(trailing: 50)", chrome: false))
        click(screen, CGPoint(x: 260, y: 15))
        XCTAssertEqual(value(screen), "query ")
    }

    func testClearAfterBlurEmptiesThenClosesWithoutTakingTheKeyboard() throws {
        for loading in [false, true] {
            let screen = try open(Self.bound("cat", ".id(\"search\").loading(\(loading)).onFocus { emit(\"focus\", focused, responder) }"))
            click(screen, text)
            screen.unfocus()
            screen.frame(size, scale: 1, time: time)
            if loading {
                click(screen, CGPoint(x: 271, y: 4))
                XCTAssertEqual(value(screen), "query cat")
                screen.unfocus()
            }
            events = []
            for staysOpen in [true, false] {
                click(screen, button)
                XCTAssertFalse(screen.editing)
                if staysOpen {
                    XCTAssertTrue(events.isEmpty)
                    XCTAssertEqual(value(screen), "query ")
                } else {
                    XCTAssertEqual(events.last, "focus false false")
                }
            }
        }
    }

    func testClickingTheSpinnerCancelsTheSearch() throws {
        let screen = try openSearch(Self.bound("cat", ".loading(true)"))
        XCTAssertTrue(screen.editing)
        click(screen, button)
        XCTAssertEqual(value(screen), "query ")
        XCTAssertTrue(screen.editing)
        click(screen, button)
        XCTAssertFalse(screen.editing)
    }

    func testALeadingBlankOrANewlineIsRefused() throws {
        let screen = try openSearch(Self.unbound)
        type(screen, " ")
        screen.type("\n")
        type(screen, "a")
        screen.type("\n")
        XCTAssertEqual(events, ["change a"])
        XCTAssertEqual(screen.accessNodes().first?.value, "a")
    }

    func testAccessibilitySeparatesSearchTermsAndKeepsTheFinalSpaceInTheEditor() throws {
        let screen = try open(Self.bound("old"))
        let node = try XCTUnwrap(screen.accessNodes().first)
        screen.perform(node, .edit, value: .nan, text: "pass\r\ncode\n")
        XCTAssertEqual(screen.accessNodes().first?.value, "pass code ")
        XCTAssertEqual(value(screen), "query pass code")
    }

    func testEachPastedLineBreakLeavesOneSpaceInSearch() throws {
        let screen = try openSearch(Self.bound(""))
        screen.paste("one\r\ntwo\n\nthree\n")
        let field = try XCTUnwrap(screen.typing)
        XCTAssertEqual(field.edit.text, "one two  three ")
        field.select(0..<field.edit.length)
        screen.edit(4, session: field.session, range: nil, text: "four\n\nfive\n", selected: nil)
        XCTAssertEqual(field.edit.text, "four  five ")
        XCTAssertEqual(value(screen), "query four  five")
    }
}
