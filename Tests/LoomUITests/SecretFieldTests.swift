import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

private final class SecretInput: LoomSecretInput {
    static var created = 0
    let field = NSTextField()
    var changed: ((Value) -> Void)?
    var onSubmit: ((String) -> Void)?
    var view: NSView { field }
    var responder: NSResponder? { field }

    init(_ changed: @escaping (Value) -> Void) {
        SecretInput.created += 1
        self.changed = changed
    }

    func update(_ element: Element, theme: LoomTheme, animated: Bool) {
        if element.style.secretField.isEmpty, field.stringValue != element.style.text { field.stringValue = element.style.text }
    }

    func frame(for rect: CGRect) -> CGRect { rect }

    func shake() {}

    var secretText: String { field.stringValue }

    func setSecretText(_ text: String) {
        field.stringValue = text
    }

    func submitSecretText() {
        onSubmit?(field.stringValue)
    }

    func type(_ text: String) {
        field.stringValue = text
        changed?(.string(text))
    }
}

final class SecretFieldTests: LoomUITestCase {
    private var inputs: [SecretInput] = []

    private func make(_ source: String, native: Bool) throws -> (NSWindow, LoomMacPageView) {
        let doc = try LoomCompiler.compile(source)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        if native {
            context.nativeControls = [.textField]
            context.makeNativeControl = { [weak self] element, changed in
                guard element.kind == .textField else { return nil }
                let input = SecretInput(changed)
                self?.inputs.append(input)
                return input
            }
        }
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 400, height: 100))
        let view = openPage(document: doc, context: context, frame: NSRect(x: 0, y: 0, width: 400, height: 100), trust: .app)
        window.contentView = view
        view.updateNow()
        return (window, view)
    }

    private func key(_ code: UInt16, _ field: LoomMacPageView, _ characters: String = "") {
        let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: field.window?.windowNumber ?? 0, context: nil, characters: characters, charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code)!
        field.keyDown(with: event)
    }

    private func digit(_ d: Int, _ field: LoomMacPageView) {
        key([29, 18, 19, 20, 21, 23, 22, 26, 28, 25][d], field, "\(d)")
    }

    private func edits(_ view: LoomMacPageView) -> [[String: Value]] {
        guard case let .list(items)? = view.runtime.value(of: "edits") else { return [] }
        return items.compactMap { item in
            guard case let .record(r) = item else { return nil }
            return ["kind": r["kind"] ?? .null, "length": r["length"] ?? .null, "code": r["code"] ?? .null, "text": r["text"] ?? .null]
        }
    }

    private func everyStateValue(_ view: LoomMacPageView) -> String {
        view.runtime.document.state.map { "\($0.name)=\(String(describing: view.runtime.value(of: $0.name)))" }.joined(separator: "\n")
    }

    func testCodeTypedReachesTheHostWithoutEnteringState() throws {
        let (w, view) = try make(Self.fixture("secret-code"), native: false)
        let secret = LoomSecretField()
        var received: [String] = []
        secret.onSubmit = { received.append($0) }
        view.bindSecretField("code", secret)
        XCTAssertTrue(view.focusField(id: "code"))
        for d in [1, 2, 3] { digit(d, view) }
        XCTAssertEqual(received, [])
        XCTAssertEqual(secret.text, "123")
        digit(4, view)
        XCTAssertEqual(received, ["1234"])
        XCTAssertEqual(secret.text, "1234")
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))
        XCTAssertEqual(edits(view).map { $0["kind"] }, [.string("type"), .string("type"), .string("type"), .string("type")])
        XCTAssertEqual(edits(view).map { $0["length"] }, [.int(1), .int(2), .int(3), .int(4)])
        XCTAssertTrue(edits(view).allSatisfy { $0["code"] == .null && $0["text"] == .null })
        for secretValue in ["1234", "123", "12"] { XCTAssertFalse(everyStateValue(view).contains(secretValue)) }
        w.close()
    }

    func testTheTypedCodeSurvivesStateUpdatesAndTheHostCanClearAndFillIt() throws {
        let (w, view) = try make(Self.fixture("secret-code"), native: false)
        let secret = LoomSecretField()
        var received: [String] = []
        secret.onSubmit = { received.append($0) }
        view.bindSecretField("code", secret)
        XCTAssertTrue(view.focusField(id: "code"))
        digit(7, view)
        digit(8, view)
        view.runtime.set("locked", .bool(true))
        view.updateNow()
        view.runtime.set("locked", .bool(false))
        view.updateNow()
        XCTAssertEqual(secret.text, "78")
        secret.clear()
        XCTAssertEqual(secret.text, "")
        var cleared = view.session.handle?.observe([.string("codeCells"), .string("code"), .double(CACurrentMediaTime() + 1)])
        XCTAssertEqual((0..<4).map { _ in cleared?.byte() }, [255, 255, 255, 255])
        XCTAssertEqual(edits(view).count, 2)
        secret.set("4321")
        var filled = view.session.handle?.observe([.string("codeCells"), .string("code"), .double(CACurrentMediaTime() + 1)])
        XCTAssertEqual((0..<4).map { _ in filled?.byte() }, [4, 3, 2, 1])
        XCTAssertEqual(received, [])
        secret.submit()
        XCTAssertEqual(received, ["4321"])
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))
        w.close()
    }

    func testSubmitWithAShortCodeShakesInsteadOfSubmitting() throws {
        let (w, view) = try make(Self.fixture("secret-code"), native: false)
        let secret = LoomSecretField()
        var received: [String] = []
        secret.onSubmit = { received.append($0) }
        view.bindSecretField("code", secret)
        XCTAssertTrue(view.focusField(id: "code"))
        digit(1, view)
        secret.submit()
        XCTAssertEqual(received, [])
        view.updateNow()
        let cells = view.attachmentLayers(id: "code").flatMap { $0.sublayers ?? [] }.filter { $0.cornerRadius == 10 }
        XCTAssertEqual(cells.firstIndex { $0.borderWidth == 1 }, 1)
        secret.set("1234")
        secret.submit()
        XCTAssertEqual(received, ["1234"])
        w.close()
    }

    func testAPastedCodeSubmitsOnceThroughTheHost() throws {
        let (w, view) = try make(Self.fixture("secret-code"), native: false)
        let secret = LoomSecretField()
        var received: [String] = []
        secret.onSubmit = { received.append($0) }
        view.bindSecretField("code", secret)
        XCTAssertTrue(view.focusField(id: "code"))
        XCTAssertTrue(view.command("paste:") { "4321" })
        XCTAssertEqual(received, ["4321"])
        XCTAssertEqual(edits(view).map { $0["kind"] }, [.string("paste")])
        XCTAssertEqual(edits(view).map { $0["length"] }, [.int(4)])
        XCTAssertFalse(everyStateValue(view).contains("4321"))
        w.close()
    }

    func testAFieldBoundAfterTheCodeShowedLetsGoOfItWhenTheCodeLeaves() throws {
        let (w, view) = try make(Self.fixture("secret-code-switch"), native: false)
        let login = LoomSecretField()
        view.bindSecretField("login", login)
        XCTAssertTrue(login.isAttached)
        view.runtime.set("step", .string("pin"))
        view.updateNow()
        XCTAssertFalse(login.isAttached)
        XCTAssertTrue(view.focusField(id: "pin"))
        view.insertText("1234", replacementRange: view.selectedRange())
        XCTAssertEqual(view.secretField("pin").text, "1234")
        XCTAssertEqual(login.text, "")
        w.close()
    }

    func testAReplacedBindingStopsReadingTheField() throws {
        for native in [false, true] {
            for (source, name, id) in try [(Self.fixture("secret-code"), "code", "code"), (Self.fixture("secret-text"), "password", "password")] {
                let (w, view) = try make(source, native: native)
                let first = LoomSecretField(), second = LoomSecretField()
                var attached = 0
                second.onAttach = { attached += 1 }
                view.bindSecretField(name, first)
                view.bindSecretField(name, second)
                let element = try XCTUnwrap(view.element(id: id))
                XCTAssertTrue(view.automationType("12", into: element))
                view.runtime.set("locked", .bool(true))
                view.updateNow()
                XCTAssertEqual(second.text, "12")
                XCTAssertEqual(first.text, "")
                XCTAssertEqual(attached, 1)
                w.close()
            }
        }
    }

    func testTheHostFocusesTheField() throws {
        let (w, view) = try make(Self.fixture("secret-code"), native: false)
        let secret = LoomSecretField()
        view.bindSecretField("code", secret)
        XCTAssertTrue(secret.focus())
        XCTAssertTrue(w.firstResponder === view)
        w.close()
    }

    func testANativeTextInputIsUncontrolledAndKeepsItsTextAcrossUpdates() throws {
        let (w, view) = try make(Self.fixture("secret-text"), native: true)
        let secret = LoomSecretField()
        var received: [String] = []
        secret.onSubmit = { received.append($0) }
        view.bindSecretField("password", secret)
        let element = try XCTUnwrap(view.element(id: "password"))
        let input = try XCTUnwrap(inputs.first { $0.view === view.nativeView(id: element.style.id) })
        input.type("hunter2")
        XCTAssertEqual(secret.text, "hunter2")
        view.runtime.set("locked", .bool(true))
        view.updateNow()
        view.runtime.set("revealed", .bool(true))
        view.updateNow()
        XCTAssertEqual(secret.text, "hunter2")
        XCTAssertTrue(view.nativeView(id: element.style.id) === input.view)
        XCTAssertEqual(edits(view).map { $0["length"] }, [.int(7)])
        XCTAssertEqual(edits(view).map { $0["kind"] }, [.string("type")])
        XCTAssertTrue(edits(view).allSatisfy { $0["text"] == .null })
        XCTAssertFalse(everyStateValue(view).contains("hunter2"))
        input.onSubmit?("hunter2")
        XCTAssertEqual(received, ["hunter2"])
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))
        secret.clear()
        XCTAssertEqual(input.field.stringValue, "")
        secret.set("abc")
        secret.submit()
        XCTAssertEqual(received, ["hunter2", "abc"])
        w.close()
    }

    func testABindingAfterTheControlWasMadeStillAttaches() throws {
        let (w, view) = try make(Self.fixture("secret-text"), native: true)
        let element = try XCTUnwrap(view.element(id: "password"))
        let input = try XCTUnwrap(inputs.first { $0.view === view.nativeView(id: element.style.id) })
        input.type("late")
        let secret = LoomSecretField()
        view.bindSecretField("password", secret)
        XCTAssertEqual(secret.text, "late")
        w.close()
    }

    func testTheEngineFieldHandsTheTextToTheHostToo() throws {
        let (w, view) = try make(Self.fixture("secret-text"), native: false)
        let secret = LoomSecretField()
        var received: [String] = []
        secret.onSubmit = { received.append($0) }
        view.bindSecretField("password", secret)
        let element = try XCTUnwrap(view.element(id: "password"))
        XCTAssertTrue(view.focusField(id: element.style.id))
        var initial = view.editing?.body
        XCTAssertEqual(initial?.text(), "")
        view.insertText("pa55", replacementRange: view.selectedRange())
        XCTAssertEqual(edits(view).map { $0["length"] }, [.int(4)])
        XCTAssertFalse(everyStateValue(view).contains("pa55"))
        view.runtime.set("revealed", .bool(true))
        view.updateNow()
        var revealed = view.editing?.body
        XCTAssertEqual(revealed?.text(), "pa55")
        XCTAssertTrue(view.command("insertNewline:") { nil })
        XCTAssertEqual(received, ["pa55"])
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))
        XCTAssertEqual(secret.text, "pa55")
        secret.set("other")
        var replaced = view.editing?.body
        XCTAssertEqual(replaced?.text(), "other")
        secret.clear()
        var cleared = view.editing?.body
        XCTAssertEqual(cleared?.text(), "")
        secret.set("again")
        secret.submit()
        XCTAssertEqual(received, ["pa55", "again"])
        w.close()
    }

    func testAutomationTypingAppendsToTheSecretFieldAndReportsOnlyItsLength() throws {
        let (w, view) = try make(Self.fixture("secret-text"), native: true)
        let secret = LoomSecretField()
        view.bindSecretField("password", secret)
        let element = try XCTUnwrap(view.element(id: "password"))
        XCTAssertTrue(view.automationType("abc", into: element))
        XCTAssertTrue(view.automationType("de", into: element))
        XCTAssertEqual(secret.text, "abcde")
        XCTAssertEqual(edits(view).map { $0["length"] }, [.int(3), .int(5)])
        XCTAssertTrue(edits(view).allSatisfy { $0["text"] == .null })
        XCTAssertFalse(everyStateValue(view).contains("abc"))
        w.close()
    }

    func testAutomationTypingFillsASecretCodeField() throws {
        let (w, view) = try make(Self.fixture("secret-code"), native: false)
        let secret = LoomSecretField()
        view.bindSecretField("code", secret)
        let element = try XCTUnwrap(view.element(id: "code"))
        XCTAssertTrue(view.automationType("12", into: element))
        XCTAssertEqual(secret.text, "12")
        XCTAssertEqual(edits(view).map { $0["length"] }, [.int(2)])
        w.close()
    }

    func testTheEngineFieldHidesSecureTextUntilItIsRevealed() throws {
        for startsRevealed in [false, true] {
            let (w, view) = try make("""
            state password = "hunter2"
            state revealed = \(startsRevealed)
            VStack { TextField("Password", text: $password).secure(!revealed).id("password").frame(width: 200, height: 20) }
            """, native: false)
            let element = try XCTUnwrap(view.element(id: "password"))
            XCTAssertEqual(element.style.secure, !startsRevealed)
            XCTAssertTrue(view.focusField(id: element.style.id))
            for revealed in [!startsRevealed, startsRevealed, !startsRevealed] {
                view.runtime.set("revealed", .bool(revealed))
                view.updateNow()
                let field = try XCTUnwrap(view.element(id: "password"))
                XCTAssertEqual(field.style.secure, !revealed)
                var current = view.editing?.body
                XCTAssertEqual(current?.text(), "hunter2")
                XCTAssertNotNil(view.editing)
                XCTAssertEqual(view.subviews.filter { $0 is NSTextField }, [])
            }
            w.close()
        }
    }

    func testARevealedPasswordIsStillAnnouncedAsSecure() throws {
        let (window, view) = try make(Self.fixture("secret-text"), native: false)
        defer { window.close() }
        window.orderFront(nil)
        let spoken = try XCTUnwrap(view.accessibilityChildren()?.compactMap { $0 as? LoomAccessibilityElement }.first { $0.accessibilityRole() == .textField })
        XCTAssertTrue(view.focusField(id: "password"))
        view.insertText("hunter2", replacementRange: view.selectedRange())
        view.runtime.set("revealed", .bool(true))
        view.updateNow()
        XCTAssertFalse(try XCTUnwrap(view.element(id: "password")).style.secure)
        XCTAssertEqual(spoken.accessibilitySubrole(), .secureTextField)
        view.runtime.set("revealed", .bool(false))
        view.updateNow()
        XCTAssertTrue(try XCTUnwrap(view.element(id: "password")).style.secure)
        XCTAssertEqual(spoken.accessibilitySubrole(), .secureTextField)
    }

    func testAFieldWithoutTheModifierKeepsItsBindingAndPayloads() throws {
        let doc = try LoomCompiler.compile(Self.fixture("secret-component"))
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 400, height: 100))
        let view = openPage(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 400, height: 100), trust: .app)
        window.contentView = view
        view.updateNow()
        let element = try XCTUnwrap(view.element(id: "name"))
        XCTAssertEqual(element.style.secretField, "")
        XCTAssertTrue(view.focusField(id: element.style.id))
        view.insertText("Ada", replacementRange: view.selectedRange())
        XCTAssertEqual(view.runtime.value(of: "name"), .string("Ada"))
        XCTAssertTrue(view.command("insertNewline:") { nil })
        XCTAssertEqual(view.runtime.value(of: "submitted"), .list([.string("Ada")]))
        window.close()
    }

    func testTheEngineFieldKeepsTypedAndPastedTextWithinItsLimit() throws {
        let (w, view) = try make(Self.fixture("field-pin-limit"), native: false)
        let element = try XCTUnwrap(view.element(id: "pin"))
        XCTAssertTrue(view.focusField(id: element.style.id))
        view.insertText("123456", replacementRange: view.selectedRange())
        view.updateNow()
        var pasted = view.editing?.body
        XCTAssertEqual(pasted?.text(), "1234")
        XCTAssertEqual(view.runtime.value(of: "pin"), .string("1234"))
        view.doCommand(by: #selector(NSResponder.moveToBeginningOfLine(_:)))
        view.doCommand(by: #selector(NSResponder.moveRight(_:)))
        view.insertText("9", replacementRange: view.selectedRange())
        view.updateNow()
        var afterInsert = view.editing?.body
        XCTAssertEqual(afterInsert?.text(), "1234")
        XCTAssertEqual(view.runtime.value(of: "pin"), .string("1234"))
        XCTAssertEqual(view.selectedRange(), NSRange(location: 1, length: 0))
        w.close()
    }

    func testTheModifierIsAStyleProperty() throws {
        let (w, view) = try make(Self.fixture("secret-code"), native: false)
        XCTAssertEqual(try XCTUnwrap(view.element(id: "code")).style.secretField, "code")
        XCTAssertEqual(try XCTUnwrap(view.element(id: "shown")).style.secretField, "")
        w.close()
    }

    func testTheAgentTreeHidesSecretFields() throws {
        let (w, view) = try make(Self.fixture("secret-text"), native: false)
        let item = view.agentTree(limit: 20).first { ($0["id"] as? String) == "password" }
        XCTAssertEqual(item?["secure"] as? Bool, true)
        w.close()
    }
}
