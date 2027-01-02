@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class SearchFieldTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 300, height: 30) }

    private func value(_ screen: Screen) -> String? {
        events = []
        screen.send("read")
        return events.last
    }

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

    func testAccessibilitySeparatesSearchTermsAndKeepsTheFinalSpaceInTheEditor() throws {
        let screen = try open(Self.bound("old"))
        let node = try XCTUnwrap(screen.accessNodes().first)
        screen.perform(node, .edit, value: .nan, text: "pass\r\ncode\n")
        XCTAssertEqual(screen.accessNodes().first?.value, "pass code ")
        XCTAssertEqual(value(screen), "query pass code")
    }
}
