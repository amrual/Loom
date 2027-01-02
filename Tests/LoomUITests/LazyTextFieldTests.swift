import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class FakeInput: LoomNativeTextInput {
    static var created = 0
    let field = NSTextField()
    var shakes = 0
    var onSubmit: ((String) -> Void)?
    var view: NSView { field }
    var responder: NSResponder? { field }

    init() { FakeInput.created += 1 }

    func update(_ element: Element, theme: LoomTheme, animated: Bool) {
        if field.stringValue != element.style.text { field.stringValue = element.style.text }
    }

    func frame(for rect: CGRect) -> CGRect { rect.insetBy(dx: -5, dy: -8) }

    func shake() { shakes += 1 }
}

final class LazyTextFieldTests: LoomUITestCase {
    private func context(lazy: Bool) -> LoomUIContext {
        var context = LoomUIContext(theme: .light, localize: { $0 })
        guard !lazy else { return context }
        context.nativeControls = [.textField]
        context.makeNativeControl = { element, _ in element.kind == .textField ? FakeInput() : nil }
        return context
    }

    func makeView(lazy: Bool = true) throws -> (LoomMacPageView, NSWindow) {
        let doc = try LoomCompiler.compile(Self.fixture("lazy-fields"))
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 200))
        let view = openPage(document: doc, context: context(lazy: lazy), frame: NSRect(x: 0, y: 0, width: 300, height: 200))
        window.contentView = view
        view.updateNow()
        return (view, window)
    }

    func testFieldsAreDrawnUntilFocused() throws {
        FakeInput.created = 0
        let (view, window) = try makeView()
        defer { window.close() }
        XCTAssertEqual(FakeInput.created, 0)
        XCTAssertTrue(view.subviews.isEmpty)
        XCTAssertEqual(view.elements(where: { $0.kind == .textField }).map { $0.style.text.isEmpty ? $0.style.placeholder : $0.style.text }, ["hello", "second"])
        XCTAssertNotNil(view.pageRect(id: "a"))
        XCTAssertTrue(view.hasTextInput)
        XCTAssertEqual(FakeInput.created, 0)
        view.runtime.set("a", .string("changed"))
        view.updateNow()
        XCTAssertEqual(view.element(id: "a")?.style.text, "changed")
        XCTAssertEqual(FakeInput.created, 0)
    }

    func testHasEnteredTextFollowsFieldText() throws {
        let (view, window) = try makeView()
        defer { window.close() }
        XCTAssertTrue(view.hasEnteredText)
        view.runtime.set("a", .string(""))
        view.updateNow()
        XCTAssertFalse(view.hasEnteredText)
        XCTAssertTrue(view.focusField(id: "b"))
        view.runtime.set("b", .string("typed"))
        view.updateNow()
        XCTAssertTrue(view.hasEnteredText)
    }

    func testFocusFieldCreatesOnlyThatField() throws {
        FakeInput.created = 0
        let (view, window) = try makeView()
        defer { window.close() }
        XCTAssertTrue(view.focusField(id: "b"))
        XCTAssertEqual(view.focusedFieldId, "b")
        XCTAssertTrue(window.firstResponder === view)
        XCTAssertTrue(view.subviews.isEmpty)
        XCTAssertNotNil(view.pageRect(id: "a"))
        view.runtime.set("b", .string("typed"))
        view.updateNow()
        var active = view.editing?.body
        XCTAssertEqual(active?.text(), "typed")
        XCTAssertEqual(view.focusedFieldId, "b")
        XCTAssertEqual(FakeInput.created, 0)
    }

    func testFirstResponderShakeAndThemeKeepCreatedFields() throws {
        FakeInput.created = 0
        let (view, window) = try makeView(lazy: false)
        defer { window.close() }
        let first = try XCTUnwrap(view.firstTextInputResponder() as? NSTextField)
        XCTAssertEqual(first.stringValue, "hello")
        XCTAssertEqual(FakeInput.created, 2)
        view.shake(id: "b", silent: true)
        XCTAssertEqual(FakeInput.created, 2)
        view.replaceTheme(.dark)
        XCTAssertEqual(FakeInput.created, 2)
        XCTAssertTrue(view.nativeView(id: "a") === first)
        XCTAssertNotNil(view.nativeView(id: "b"))
    }

    func testClickOnDrawnFieldCreatesItWithoutSubmitting() throws {
        FakeInput.created = 0
        let (view, window) = try makeView()
        defer { window.close() }
        var emitted: [String] = []
        view.onEmit = { name, _ in emitted.append(name) }
        let frame = try XCTUnwrap(view.pageRect(id: "a"))
        let p = CGPoint(x: frame.midX, y: frame.midY)
        XCTAssertNil(view.focusedFieldId)
        var pointer = view.session.handle?.observe([.string("cursor"), .double(p.x), .double(p.y), .bool(false), .bool(false), .null, .bool(false), .bool(false), .bool(false)])
        XCTAssertEqual(pointer?.text(), "iBeam")
        let location = view.convert(p, to: nil)
        let down = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: location, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        let up = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseUp, location: location, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 0))
        NSApp.postEvent(up, atStart: false)
        view.mouseDown(with: down)
        XCTAssertEqual(FakeInput.created, 0)
        XCTAssertEqual(emitted, [])
        XCTAssertEqual(view.focusedFieldId, "a")
    }

    func testWithoutPreviewFieldsAreCreatedAtOnce() throws {
        FakeInput.created = 0
        let (view, window) = try makeView(lazy: false)
        defer { window.close() }
        XCTAssertEqual(FakeInput.created, 2)
        XCTAssertEqual(view.subviews.count, 2)
    }

    func testPreviewUpdatesWhenForegroundColorChanges() throws {
        FakeInput.created = 0
        let colored = try Self.fixture("lazy-fields-color")
        let doc = try LoomCompiler.compile(colored)
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 200))
        let view = openPage(document: doc, context: context(lazy: true), frame: window.contentView!.bounds)
        window.contentView = view
        view.updateNow()
        defer { window.close() }
        XCTAssertEqual(view.element(id: "a")?.effectiveForeground, .token("text"))
        XCTAssertEqual(FakeInput.created, 0)
        let before = try pixels(view)
        view.runtime.set("bad", .bool(true))
        view.updateNow()
        XCTAssertEqual(view.element(id: "a")?.effectiveForeground, .token("red"))
        XCTAssertNotEqual(try pixels(view), before)
        XCTAssertEqual(FakeInput.created, 0)
    }
}

extension EngineLeakTests {
    func testLazyTextFieldsAndTheirNativeControlsAreFreed() throws {
        weak var weakView: LoomMacPageView?
        weak var weakField: NSView?
        weak var weakLayer: CALayer?
        try autoreleasepool {
            let lab = LazyTextFieldTests()
            let (view, window) = try lab.makeView(lazy: false)
            XCTAssertTrue(view.focusField(id: "a"))
            weakView = view
            weakField = view.subviews.first
            weakLayer = view.layer
            window.makeFirstResponder(nil)
            window.contentView = nil
            window.close()
        }
        let deadline = Date().addingTimeInterval(5)
        while (weakView != nil || weakField != nil || weakLayer != nil) && Date() < deadline {
            autoreleasepool { RunLoop.main.run(until: Date().addingTimeInterval(0.005)) }
        }
        XCTAssertNil(weakView)
        XCTAssertNil(weakField)
        XCTAssertNil(weakLayer)
    }
}
