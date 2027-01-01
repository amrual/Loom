#if os(Linux) || os(Windows)
@testable import LoomRenderer
import LoomCore
import LoomUI
import XCTest

final class PageMenuGuardTests: ScreenTestCase {
    private var copies: [String] = []

    private func draw(_ screen: Screen) { for _ in 0..<2 { screen.frame(size, scale: 1, time: 0) } }

    private func recordCopy(_ text: String) -> Bool {
        copies.append(text)
        return true
    }

    private func field() throws -> Screen {
        let screen = try open("state hidden = false\nVStack { TextField(\"Name\").secretField(hidden ? \"key\" : \"\").id(\"field\").fillWidth(); TextField(\"Other\").id(\"other\").fillWidth(); Spacer() }")
        let e = try element(screen, "field")
        screen.click(screen.window(e).apply(CGPoint(x: 30, y: e.frame.height / 2)))
        draw(screen)
        for letter in "word" { screen.edit(0, session: try XCTUnwrap(screen.typing?.session), range: nil, text: String(letter), selected: nil) }
        draw(screen)
        screen.key("a", modifiers: 18)
        screen.click(screen.window(e).apply(CGPoint(x: 30, y: e.frame.height / 2)), button: 1)
        draw(screen)
        XCTAssertTrue(try XCTUnwrap(screen.openMenu).enabled.contains(.copy))
        return screen
    }

    func testLeavingTheWindowClosesTheMenusOfFieldsAndText() throws {
        let active = Screen.isWindowActive
        defer { Screen.isWindowActive = active }
        var isActive = true
        Screen.isWindowActive = { isActive }
        let typing = try field(), window = try open("Media(\"screen:child\").frame(width: 400, height: 300)")
        let child = try open("TextField(\"Name\").frame(width: 400, height: 300)")
        window.embedded = { $0 == "screen:child" ? child : nil }
        draw(window)
        window.click(CGPoint(x: 50, y: 40), button: 1)
        draw(window)
        XCTAssertNotNil(typing.openMenu)
        XCTAssertNotNil(child.openMenu)
        isActive = false
        for screen in [typing, window] { draw(screen) }
        XCTAssertNil(typing.openMenu)
        XCTAssertNil(child.openMenu)
        isActive = true
        for screen in [typing, window] { draw(screen) }
        XCTAssertNil(typing.openMenu)
        XCTAssertNil(child.openMenu)
    }

    func testAClickAfterAChosenRowStillWorks() throws {
        let screen = try open("state taps = 0\nVStack { TextField(\"Name\").id(\"field\").fillWidth(); Rect().frame(width: 100, height: 40).id(\"button\").onTap { taps += 1 }; Spacer() }")
        let e = try element(screen, "field"), button = try element(screen, "button")
        screen.click(screen.window(e).apply(CGPoint(x: 30, y: e.frame.height / 2)))
        draw(screen)
        for letter in "word" { screen.edit(0, session: try XCTUnwrap(screen.typing?.session), range: nil, text: String(letter), selected: nil) }
        draw(screen)
        screen.click(screen.window(e).apply(CGPoint(x: 30, y: e.frame.height / 2)), button: 1)
        draw(screen)
        screen.chooseRow(.selectAll)
        draw(screen)
        XCTAssertNil(screen.openMenu)
        screen.click(screen.window(button).apply(CGPoint(x: 50, y: 20)))
        XCTAssertEqual(screen.runtime.value(of: "taps"), .int(1))
    }

    func testCutAndCopyDoNothingOnAFieldThatTurnedSecretUnderItsMenu() throws {
        hold(Screen.copy, recordCopy) { Screen.copy = $0 }
        for command in [LoomEditCommand.copy, .cut] {
            let screen = try field(), menu = try XCTUnwrap(screen.openMenu)
            screen.runtime.set("hidden", .bool(true))
            screen.key("escape", modifiers: 0)
            draw(screen)
            screen.choose(PageMenu.Choice(command: command, range: nil, word: ""), of: menu)
            draw(screen)
            XCTAssertEqual(copies, [], "\(command)")
        }
    }

    func testAMenuClosesWhenItsFieldTurnsSecret() throws {
        let screen = try field()
        screen.runtime.set("hidden", .bool(true))
        draw(screen)
        draw(screen)
        XCTAssertNil(screen.openMenu)
    }

    func testAMenuClosesWhenItsFieldIsTakenFromThePage() throws {
        let screen = try open("state shown = true\nVStack { if shown { TextField(\"Name\").id(\"field\").fillWidth() }; Spacer() }")
        draw(screen)
        let e = try element(screen, "field")
        screen.click(screen.window(e).apply(CGPoint(x: 30, y: e.frame.height / 2)), button: 1)
        draw(screen)
        XCTAssertNotNil(screen.openMenu)
        screen.runtime.set("shown", .bool(false))
        draw(screen)
        draw(screen)
        XCTAssertNil(screen.openMenu)
    }

    func testAMenuOfAFieldDoesNothingWhenTheFieldIsGone() throws {
        hold(Screen.copy, recordCopy) { Screen.copy = $0 }
        let screen = try field(), menu = try XCTUnwrap(screen.openMenu)
        screen.key("escape", modifiers: 0)
        let other = try element(screen, "other")
        screen.click(screen.window(other).apply(CGPoint(x: 30, y: other.frame.height / 2)))
        draw(screen)
        for letter in "next" { screen.edit(0, session: try XCTUnwrap(screen.typing?.session), range: nil, text: String(letter), selected: nil) }
        draw(screen)
        screen.key("a", modifiers: 18)
        draw(screen)
        screen.key("c", modifiers: 18)
        XCTAssertEqual(copies, ["next"])
        copies = []
        draw(screen)
        screen.choose(PageMenu.Choice(command: .copy, range: nil, word: ""), of: menu)
        XCTAssertEqual(copies, [])
    }

    private func opensNoMenu(_ source: String, line: UInt = #line, _ set: (Screen) -> Void = { _ in }) throws {
        let screen = try open("VStack { \(source); Spacer() }")
        set(screen)
        draw(screen)
        let e = try element(screen, "text")
        let rect = try XCTUnwrap(screen.type.placed(e).rects(0..<4).first)
        screen.click(screen.window(e).apply(CGPoint(x: rect.midX, y: rect.midY)), button: 1)
        draw(screen)
        XCTAssertNil(screen.openMenu, line: line)
    }

    func testAPlainTextWithLinkHandlingHasACopyMenu() throws {
        let screen = try open("VStack { Text(\"word\").onLink { }.id(\"text\"); Spacer() }")
        draw(screen)
        let e = try element(screen, "text")
        screen.click(screen.window(e).apply(CGPoint(x: 10, y: e.frame.height / 2)), button: 1)
        draw(screen)
        XCTAssertNotNil(screen.openMenu)
    }

    func testASecretTextHasNoCopyMenu() throws {
        try opensNoMenu("Text(\"word\").secretText(\"phrase\").onLink { }.frame(width: 200, height: 40).id(\"text\")")
    }

    func testAScreenThatRefusesSelectionHasNoCopyMenu() throws {
        try opensNoMenu("Text(\"word\").onLink { }.id(\"text\")") { $0.maySelect = { false } }
    }

    func testACoveredSpoilerHasNoCopyMenu() throws {
        try opensNoMenu("Text(\"||hidden word||\").markdown(.rich).onLink { }.frame(width: 200, height: 40).id(\"text\")")
    }

    private final class Host: ScreenTextHost {
        var holdsHostedTextSelection: Bool { false }
        func takesCopy(_ text: String, ofSelection: Bool) -> Bool { false }
        func keepsTextSelection(in selected: Element, pressing element: Element) -> Bool { false }
        func pressed(onText: Bool, extending: Bool) {}
        func takePointerFocus() {}
        func opensTextMenu(_ element: Element, at local: CGPoint, _ pointed: PointedText, anywhere: Bool) -> Bool? { true }
    }

    func testTheHostsOwnTextMenuIsAskedFirst() throws {
        let host = Host()
        try opensNoMenu("Text(\"word\").onLink { }.id(\"text\")") { $0.textHost = host }
    }

    func testTheCopiedTextIsTheOneTheMenuOpenedOn() throws {
        hold(Screen.copy, recordCopy) { Screen.copy = $0 }
        let screen = try open("state text = \"first\"\nVStack { Text(text).selectable().id(\"text\"); Spacer() }")
        let e = try element(screen, "text")
        let word = screen.window(e).apply(CGPoint(x: 10, y: e.frame.height / 2))
        screen.click(word, clicks: 2)
        screen.click(word, button: 1)
        draw(screen)
        XCTAssertNotNil(screen.openMenu)
        screen.runtime.set("text", .string("second"))
        draw(screen)
        screen.chooseRow(.copy)
        XCTAssertEqual(copies, ["first"])
    }
}
#endif
