@testable import LoomDesktop
@testable import LoomRenderer
@testable import LoomCore

final class CodeFieldTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 300, height: 120) }
    private func open(_ code: String, outside: String = "", rightToLeft: Bool = false) throws -> (screen: Screen, field: Element) {
        let screen = try super.open("""
        state code = "\(code)"
        state name = ""
        state locked = false
        VStack(spacing: 0) {
            CodeField(count: 4, code: $code).id("code").accessibilityLabel("Login code").disabled(locked)
                .onChange { emit("edit", newValue.kind, newValue.code) }.onTap { emit("submit", code) }
            TextField("Name", text: $name).id("name").frame(width: 200, height: 40)
        }\(outside)
        """, rightToLeft: rightToLeft)
        return (screen, try XCTUnwrap(screen.element(withId: "code")))
    }

    private func press(_ keys: String..., in screen: Screen) {
        for key in keys {
            let name = key.split(separator: "+").last.map(String.init) ?? key
            screen.key(name, modifiers: (key.hasPrefix("shift+") ? 1 : 0) | (key.hasPrefix("ctrl+") ? 18 : 0))
        }
    }

    private func click(_ x: CGFloat, in screen: Screen, _ field: Element, button: UInt32 = 0) {
        let frame = screen.absoluteFrame(field), p = CGPoint(x: frame.minX + x, y: frame.midY)
        screen.click(p, button: button)
    }

    private func focused(_ screen: Screen, _ field: Element) -> Int? {
        guard let caret = screen.typedField.flatMap({ screen.rustFieldElement === field ? $0.frame : nil }) else { return nil }
        let origin = screen.absoluteFrame(field).origin
        return LoomCodeCells(count: 4, in: field.frame.size).index(at: CGPoint(x: caret.midX - origin.x, y: caret.midY - origin.y))
    }

    func testTheOtherMouseButtonsTakeTheCellUnderThem() throws {
        let paste = Screen.pasteSelection
        defer { Screen.pasteSelection = paste }
        let (screen, field) = try open("1"), places = LoomCodeCells(count: 4, in: field.frame.size)
        click(places.frame(2).midX, in: screen, field, button: 1)
        XCTAssertEqual(screen.openMenu?.enabled, [.paste])
        press("escape", in: screen)
        XCTAssertEqual(focused(screen, field), 2)
        var pastes = 0
        Screen.pasteSelection = { pastes += 1 }
        click(places.frame(3).midX, in: screen, field, button: 2)
        XCTAssertEqual(focused(screen, field), 3)
        XCTAssertEqual(pastes, 1)
    }
}
