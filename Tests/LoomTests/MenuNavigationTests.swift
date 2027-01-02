import LoomCore
import XCTest

final class MenuNavigationTests: XCTestCase {
    private let separator = LoomMenuEntry(title: "", separator: true)

    func testPurifyCleansTheSeparatorsOfSubmenus() {
        let copy = LoomMenuEntry(title: "Copy")
        let inner = LoomMenuEntry(title: "Inner", submenu: [copy, separator])
        let outer = LoomMenuEntry(title: "More", submenu: [separator, inner, separator, separator, copy, separator])
        let submenu = LoomMenuEntry.purify([outer])[0].submenu
        XCTAssertEqual(submenu.map(\.title), ["Inner", "", "Copy"])
        XCTAssertEqual(submenu.first?.submenu.map(\.title), ["Copy"])
    }

    func testAReturnKeyIsNamedWithItsModifiers() {
        let key = LoomMenuNavigation.ReturnKey(control: true, option: true, shift: true, command: true)
        XCTAssertEqual(key.label(for: "\r"), "⌃⌥⇧⌘↩")
        XCTAssertEqual(key.label(for: "\u{3}"), "⌃⌥⇧⌘⌤")
        XCTAssertNil(key.label(for: "r"))
    }
}
