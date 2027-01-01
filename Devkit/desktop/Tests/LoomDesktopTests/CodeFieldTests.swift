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

    private func click(_ x: CGFloat, in screen: Screen, _ field: Element, button: UInt32 = 0) {
        let frame = screen.absoluteFrame(field), p = CGPoint(x: frame.minX + x, y: frame.midY)
        screen.click(p, button: button)
    }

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

    func testALockedFieldKeepsTheKeyboardAndItsDigits() throws {
        let (screen, field) = try open("12")
        XCTAssertTrue(screen.focus(on: "code"))
        let session = try XCTUnwrap(screen.typing?.session)
        screen.runtime.set("locked", .bool(true))
        XCTAssertEqual(cells(screen, field), "12__")
        XCTAssertEqual(screen.accessNodes().prefix(5).map(\.focused), [false, false, false, true, false])
        try type("3", in: screen)
        press("backspace", in: screen)
        screen.paste("1234")
        screen.edit(1, session: UInt32(session), range: nil, text: "9", selected: nil)
        screen.edit(0, session: UInt32(session), range: 0..<2, text: "9", selected: nil)
        screen.openFocusedMenu()
        XCTAssertNil(screen.openMenu)
        XCTAssertEqual(cells(screen, field), "12__")
        XCTAssertEqual(events, [])
        screen.runtime.set("locked", .bool(false))
        XCTAssertEqual(cells(screen, field), "12__")
        try type("3", in: screen)
        XCTAssertEqual(events, ["edit type 123"])
        screen.runtime.set("locked", .bool(true))
        XCTAssertEqual(cells(screen, field), "123_")
        press("tab", in: screen)
        XCTAssertEqual(screen.rustFieldElement?.style.id, "name")
    }

    func testACompleteCodeIsSubmittedAfterItsFieldLostTheKeyboard() throws {
        let (screen, field) = try open("")
        screen.emitted = { [weak self, weak screen] name, args in
            self?.events.append(([name] + args.map(\.text)).joined(separator: " "))
            if name == "edit", args.last?.text == "1234" { screen?.unfocus() }
            return true
        }
        XCTAssertTrue(screen.focus(on: "code"))
        try type("123", in: screen)
        XCTAssertEqual(cells(screen, field), "123_")
        events = []
        try type("4", in: screen)
        XCTAssertEqual(events, ["edit type 1234", "submit 1234"])
        XCTAssertFalse(screen.editing)
    }

    func testTypedDigitsFollowTheCells() throws {
        let (screen, field) = try open("1234")
        XCTAssertTrue(screen.focus(on: "code"))
        click(LoomCodeCells(count: 4, in: field.frame.size).frame(1).midX, in: screen, field)
        let session = try XCTUnwrap(screen.typing?.session)
        screen.edit(0, session: UInt32(session), range: nil, text: "٩", selected: nil)
        press("backspace", in: screen)
        press("tab", in: screen)
        press("backspace", in: screen)
        XCTAssertEqual(cells(screen, field), "19_4")
        XCTAssertEqual(focused(screen, field), 1)
        screen.key("tab", modifiers: 1)
        XCTAssertEqual(focused(screen, field), 0)
        XCTAssertEqual(events, ["edit type 1934", "edit delete 194"])
        screen.edit(0, session: UInt32(session), range: nil, text: "12341234", selected: nil)
        XCTAssertEqual(cells(screen, field), "1234")
        XCTAssertEqual(events.filter { $0.hasPrefix("submit") }, ["submit 1234"])
    }

    func testAScreenReaderReadsAndTakesTheCells() throws {
        let secret = try super.open("VStack { CodeField(count: 4).secretField(\"code\") }")
        secret.setText("code", "1234")
        let cells = secret.accessNodes()
        XCTAssertEqual(cells.map(\.label), ["", "Digit 1 of 4", "Digit 2 of 4", "Digit 3 of 4", "Digit 4 of 4"])
        XCTAssertEqual(cells.map(\.value), ["", "", "", "", ""])
        XCTAssertEqual(cells.map { $0.allowed.contains(.focus) }, [false, true, true, true, true])
        let told = { (sensitive: Bool) in secret.accessNodes(readsSensitive: sensitive).map { "\(($0.part, $0.role, $0.frame, $0.label, $0.value, $0.help, $0.enabled, $0.allowed.rawValue))" } }
        for sensitive in [false, true] {
            let answers = ["", "12", "1234"].map { typed in
                secret.setText("code", typed)
                secret.frame(size, scale: 1, time: 0)
                XCTAssertEqual(secret.secretField("code").text, typed)
                return told(sensitive)
            }
            XCTAssertEqual(answers[0].count, 5)
            XCTAssertEqual(answers[0], answers[1])
            XCTAssertEqual(answers[0], answers[2])
            XCTAssertFalse(answers[2].joined().contains("1234"))
        }
        secret.perform(secret.accessNodes()[3], .focus, value: .nan, text: "")
        secret.frame(size, scale: 1, time: 1)
        XCTAssertEqual(secret.accessNodes().map(\.focused), [false, false, false, true, false])
        let plain = try super.open("state code = \"1234\"\nVStack { CodeField(count: 4, text: $code) }")
        XCTAssertEqual(plain.accessNodes().map(\.value).filter { !$0.isEmpty }, ["1234", "1", "2", "3", "4"])
    }
}
