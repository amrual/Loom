@testable import LoomDesktop
@testable import LoomRenderer
@testable import LoomCore

final class CodeFieldTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 300, height: 120) }
    private var beeps = 0

    override func setUp() {
        super.setUp()
        beeps = 0
        let beep = Screen.beep
        Screen.beep = { [weak self] in self?.beeps += 1 }
        addTeardownBlock { Screen.beep = beep }
    }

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

    private func type(_ text: String, in screen: Screen) throws { screen.edit(0, session: try XCTUnwrap(screen.typing?.session), range: nil, text: text, selected: nil) }

    private func cells(_ screen: Screen, _ field: Element) -> String {
        time += 1
        screen.frame(size, scale: 1, time: time)
        guard screen.drawsRustPage, var cells = screen.hostedPage?.observe([.string("codeCells"), .string(field.style.id), .double(time + 1)]) else { return "" }
        return (0..<4).map { _ in cells.byte().map { $0 == .max ? "_" : String($0) } ?? "" }.joined()
    }

    private func focused(_ screen: Screen, _ field: Element) -> Int? {
        guard let caret = screen.typedField.flatMap({ screen.rustFieldElement === field ? $0.frame : nil }) else { return nil }
        let origin = screen.absoluteFrame(field).origin
        return LoomCodeCells(count: 4, in: field.frame.size).index(at: CGPoint(x: caret.midX - origin.x, y: caret.midY - origin.y))
    }

    func testTheRightButtonTakesTheCellUnderIt() throws {
        let (screen, field) = try open("1"), places = LoomCodeCells(count: 4, in: field.frame.size)
        let frame = screen.absoluteFrame(field)
        try pressLed(screen, [CGPoint(x: frame.minX + places.frame(2).midX, y: frame.midY)], size, secondary: true) {
            XCTAssertEqual(screen.openMenu?.enabled, [.paste])
            self.press("escape", in: screen)
            XCTAssertEqual(self.focused(screen, field), 2)
        }
    }
}
