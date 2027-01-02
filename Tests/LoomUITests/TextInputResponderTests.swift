import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TextInputResponderTests: XCTestCase {
    private final class SelectAllReceiver: NSView {
        var received = 0
        override func selectAll(_ sender: Any?) { received += 1 }
    }

    func testEditingActionsWithoutADocumentFieldPassToTheNextResponder() throws {
        let doc = try LoomCompiler.compile("Text(\"plain\")")
        let frame = NSRect(x: 0, y: 0, width: 300, height: 200)
        let view = openPage(document: doc, frame: frame)
        for action in [#selector(NSResponder.selectAll(_:)), #selector(NSResponder.uppercaseWord(_:)), #selector(NSResponder.lowercaseWord(_:)), #selector(NSResponder.capitalizeWord(_:))] {
            _ = view.perform(action, with: nil)
        }
        let receiver = SelectAllReceiver(frame: frame)
        receiver.addSubview(view)
        view.selectAll(nil)
        XCTAssertEqual(receiver.received, 1)
    }

    func testFallbackTextFieldExposesItsDisabledStateToAppKit() throws {
        let doc = try LoomCompiler.compile(Self.fixture("field-disabled"))
        let frame = NSRect(x: 0, y: 0, width: 300, height: 200)
        let window = makeWindow(frame: frame, deferred: true)
        defer { window.close() }
        let view = openPage(document: doc, frame: frame)
        window.contentView = view
        view.updateNow()
        let element = try XCTUnwrap(view.element(id: "name"))
        let field = try XCTUnwrap(view.accessibilityChildrenThroughScrollAreas().compactMap { $0 as? LoomAccessibilityElement }.first { $0.accessibilityRole() == .textField })
        XCTAssertTrue(element.style.disabled)
        XCTAssertNil(view.firstTextInputResponder())
        XCTAssertFalse(field.isAccessibilityEnabled())
        XCTAssertFalse(view.focusField(id: "name"))
        _ = window.makeFirstResponder(nil)

        view.runtime.set("locked", .bool(false))
        view.updateNow()
        XCTAssertFalse(try XCTUnwrap(view.element(id: "name")).style.disabled)
        XCTAssertTrue(field.isAccessibilityEnabled())
        XCTAssertTrue(view.focusField(id: "name"))
        XCTAssertEqual(view.focusedFieldId, "name")

        view.runtime.set("locked", .bool(true))
        view.updateNow()
        XCTAssertFalse(field.isAccessibilityEnabled())
        XCTAssertNil(view.focusedFieldId)
    }

    func testContextRefreshLeavesFocusAndScrollWhereTheUserPutThem() throws {
        let doc = try LoomCompiler.compile(Self.fixture("field-context-refresh"))
        let frame = NSRect(x: 0, y: 0, width: 300, height: 200)
        let window = makeWindow(frame: frame, deferred: true)
        defer { window.close() }
        let container = NSView(frame: frame)
        window.contentView = container
        let view = openPage(document: doc, frame: frame)
        let other = NSTextView(frame: .zero)
        container.addSubview(view)
        container.addSubview(other)
        view.updateNow()
        let scroll = try XCTUnwrap(view.element(id: "scroll"))
        XCTAssertTrue(view.automationKey("tab"))
        XCTAssertTrue(window.firstResponder === view)
        view.scroll(scroll, by: 300)
        view.updateNow()
        let offset = try XCTUnwrap(view.scrollView("scroll")).scrollOffset
        XCTAssertGreaterThan(offset.y, 0)

        view.update(context: LoomUIContext(theme: .dark, localize: { $0 }))
        XCTAssertTrue(window.firstResponder === view)
        XCTAssertEqual(try XCTUnwrap(view.scrollView("scroll")).scrollOffset, offset)

        XCTAssertTrue(window.makeFirstResponder(other))
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }))
        XCTAssertTrue(window.firstResponder === other)
        XCTAssertEqual(try XCTUnwrap(view.scrollView("scroll")).scrollOffset, offset)
    }

    func testFirstTextInputResponderIsTheFirstFieldInDocumentOrder() throws {
        let doc = try LoomCompiler.compile(Self.fixture("field-responder-order").replacingOccurrences(of: "text: $a)", with: "text: $a).id(\"first\")").replacingOccurrences(of: "text: $b)", with: "text: $b).id(\"second\")"))
        let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 200))
        let window = makeWindow(view)
        defer { window.close() }
        XCTAssertTrue(view.firstTextInputResponder() === view)
        XCTAssertTrue(window.makeFirstResponder(view))
        XCTAssertEqual(view.focusedFieldId, "first")
        XCTAssertTrue(view.automationKey("tab"))
        XCTAssertTrue(view.firstTextInputResponder() === view)
        XCTAssertEqual(view.focusedFieldId, "second")
    }

    func testAutofocusAndTabSkipDisabledTextInputs() throws {
        let doc = try LoomCompiler.compile(Self.fixture("field-tab-order"))
        let frame = NSRect(x: 0, y: 0, width: 300, height: 200)
        let window = makeWindow(frame: frame, deferred: true)
        defer { window.close() }
        let view = openPage(document: doc, frame: frame)
        window.contentView = view
        view.updateNow()
        let name = try XCTUnwrap(view.element(id: "name"))
        let email = try XCTUnwrap(view.element(id: "email"))
        let emailField = try XCTUnwrap(view.textInputResponder(id: email.style.id))
        XCTAssertTrue(view.firstTextInputResponder() === emailField)
        XCTAssertTrue(window.makeFirstResponder(view))
        XCTAssertTrue(view.automationKey("shift+tab"))
        XCTAssertTrue(view.automationKey("tab"))
        XCTAssertEqual(view.focusedFieldId, email.style.id)
        XCTAssertTrue(window.firstResponder === emailField)

        view.runtime.set("locked", .bool(false))
        view.updateNow()
        let nameField = try XCTUnwrap(view.textInputResponder(id: name.style.id))
        XCTAssertTrue(view.firstTextInputResponder() === nameField)
        view.focus(email)
        XCTAssertTrue(view.automationKey("shift+tab"))
        XCTAssertEqual(view.focusedFieldId, name.style.id)
        XCTAssertTrue(window.firstResponder === nameField)

        view.runtime.set("locked", .bool(true))
        view.updateNow()
        XCTAssertTrue(view.automationKey("tab"))
        XCTAssertTrue(view.automationKey("shift+tab"))
        XCTAssertEqual(view.focusedFieldId, email.style.id)
    }

    func testScreensWithoutFieldsHaveNoTextInputResponder() throws {
        let doc = try LoomCompiler.compile(Self.fixture("field-free-screen"))
        let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 200))
        XCTAssertNil(view.firstTextInputResponder())
    }

    func testHiddenFieldIsSkipped() throws {
        let view = try rendered(Self.fixture("hidden-field").replacingOccurrences(of: "text: $a)", with: "text: $a).id(\"first\")").replacingOccurrences(of: "text: $b)", with: "text: $b).id(\"second\")"), width: 300, height: 200)
        XCTAssertTrue(view.firstTextInputResponder() === view)
        XCTAssertEqual(view.focusedFieldId, "second")
        view.runtime.set("show", .bool(true))
        view.updateNow()
        XCTAssertTrue(view.firstTextInputResponder() === view)
        XCTAssertEqual(view.focusedFieldId, "first")
    }
}
