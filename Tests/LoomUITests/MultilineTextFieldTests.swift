import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomTools
@_spi(LoomTools) @testable import LoomUI

final class MultilineTextFieldTests: LoomUITestCase {
    private func make(lines: Int, source: String? = nil) throws -> LoomMacPageView {
        let doc = try LoomCompiler.compile("state lines = \(lines)\n" + (source ?? Self.fixture("composer-edit")))
        let view = openPage(document: try Document(data: doc.encoded()), frame: NSRect(x: 0, y: 0, width: 320, height: 400))
        keepWindow(view, deferred: true)
        view.updateNow()
        return view
    }

    private func height(_ view: LoomMacPageView, _ id: String) throws -> CGFloat {
        try XCTUnwrap(view.element(id: id)).frame.height
    }

    func testHeightGrowsWithLinesAndStopsAtTheLimit() throws {
        let view = try make(lines: 4)
        XCTAssertEqual(try height(view, "composer"), 28)
        view.runtime.set("draft", .string("one\ntwo"))
        view.updateNow()
        let two = try height(view, "composer")
        XCTAssertGreaterThan(two, 28)
        view.runtime.set("draft", .string("one\ntwo\nthree\nfour"))
        view.updateNow()
        let four = try height(view, "composer")
        XCTAssertEqual(four - 28, (two - 28) * 3, accuracy: 0.5)
        view.runtime.set("draft", .string("1\n2\n3\n4\n5\n6\n7\n8"))
        view.updateNow()
        XCTAssertEqual(try height(view, "composer"), four)
        XCTAssertEqual(try height(view, "plain"), 28)
    }

    func testLongTextWrapsInsteadOfScrollingSideways() throws {
        let view = try make(lines: 5)
        view.runtime.set("draft", .string(String(repeating: "wrapping words ", count: 20)))
        view.updateNow()
        XCTAssertGreaterThan(try height(view, "composer"), 28)
        XCTAssertEqual(view.element(id: "composer")?.style.lineLimit, 5)
        XCTAssertEqual(try height(view, "plain"), 28)
        XCTAssertTrue(view.focusField(id: "plain"))
        view.doCommand(by: #selector(NSResponder.moveToEndOfLine(_:)))
        XCTAssertEqual(view.selectedRange().location, 300)
        let caret = view.firstRect(forCharacterRange: view.selectedRange(), actualRange: nil)
        XCTAssertTrue(try XCTUnwrap(view.window).convertToScreen(view.convert(try XCTUnwrap(view.pageRect(id: "plain")), to: nil)).contains(caret))
    }

    func testLineLimitOfOneKeepsTheSingleLineField() throws {
        let view = try make(lines: 1)
        view.runtime.set("draft", .string("one\ntwo"))
        view.updateNow()
        XCTAssertEqual(try height(view, "composer"), 28)
        XCTAssertEqual(view.element(id: "composer")?.style.lineLimit, 1)
    }

    func testShiftOrOptionReturnAddsALineAndReturnRunsOnTap() throws {
        let view = try make(lines: 5)
        view.runtime.set("draft", .string("hello"))
        view.updateNow()
        XCTAssertTrue(view.focusField(id: "composer"))
        view.doCommand(by: #selector(NSResponder.moveToEndOfLine(_:)))
        view.doCommand(by: #selector(NSResponder.insertNewlineIgnoringFieldEditor(_:)))
        XCTAssertEqual(view.runtime.value(of: "draft"), .string("hello\n"))
        XCTAssertEqual(view.runtime.value(of: "sent"), .string(""))
        view.insertText("world", replacementRange: view.selectedRange())
        XCTAssertEqual(view.runtime.value(of: "draft"), .string("hello\nworld"))
        view.doCommand(by: #selector(NSResponder.insertNewline(_:)))
        XCTAssertEqual(view.runtime.value(of: "sent"), .string("hello\nworld"))
        XCTAssertTrue(view.automationKey("shift+return"))
        XCTAssertEqual(view.runtime.value(of: "draft"), .string("\n"))
        view.doCommand(by: #selector(NSResponder.insertLineBreak(_:)))
        XCTAssertEqual(view.runtime.value(of: "draft"), .string("\n\n"))
        view.doCommand(by: #selector(NSResponder.insertNewline(_:)))
        XCTAssertEqual(view.runtime.value(of: "sent"), .string("\n\n"))
    }

    func testReturnClearsTheActiveEditorBeforeTheNextMessage() throws {
        for lines in [1, 5] {
            let view = try make(lines: lines)
            XCTAssertTrue(view.focusField(id: "composer"))
            view.insertText("first", replacementRange: view.selectedRange())
            view.updateNow()
            view.doCommand(by: #selector(NSResponder.insertNewline(_:)))
            view.updateNow()
            XCTAssertEqual(view.runtime.value(of: "sent"), .string("first"))
            XCTAssertEqual(view.runtime.value(of: "draft"), .string(""))
            XCTAssertTrue(view.window?.firstResponder === view && view.focusedFieldId == "composer")
            var cleared = view.editing?.body
            XCTAssertEqual(cleared?.text(), "")
            view.insertText("next", replacementRange: view.selectedRange())
            XCTAssertEqual(view.runtime.value(of: "draft"), .string("next"))
        }
    }

    func testContentTypeReachesTheNativeField() throws {
        guard #available(macOS 11.0, *) else { return }
        let view = try make(lines: 1, source: Self.fixture("field-content-types"))
        func type(_ id: String) throws -> NSTextContentType? { XCTAssertTrue(view.focusField(id: id)); return view.contentType }
        XCTAssertEqual(try type("user"), .username)
        XCTAssertEqual(try type("pass"), .password)
        XCTAssertEqual(try type("code"), .oneTimeCode)
        XCTAssertNil(try type("other"))
        view.runtime.set("kind", .string(""))
        view.updateNow()
        XCTAssertNil(try type("pass"))
    }

    func testTypingPastingAndComposingKeepToAllow() throws {
        let view = try make(lines: 1, source: Self.fixture("field-allow"))
        XCTAssertTrue(view.focusField(id: "amount"))
        view.insertText("12", replacementRange: view.selectedRange())
        view.selectAll(nil)
        view.insertText("abc", replacementRange: view.selectedRange())
        var rejected = view.editing?.body
        XCTAssertEqual(rejected?.text(), "12")
        XCTAssertEqual(view.selectedRange(), NSRange(location: 0, length: 2))
        view.doCommand(by: #selector(NSResponder.moveToEndOfLine(_:)))
        view.setMarkedText("a", selectedRange: NSRange(location: 1, length: 0), replacementRange: view.selectedRange())
        view.insertText("a", replacementRange: view.markedRange())
        var committed = view.editing?.body
        XCTAssertEqual(committed?.text(), "12")
        view.setMarkedText("a", selectedRange: NSRange(location: 1, length: 0), replacementRange: view.selectedRange())
        view.setMarkedText("", selectedRange: NSRange(location: 0, length: 0), replacementRange: view.markedRange())
        view.insertText("a", replacementRange: NSRange(location: 0, length: 0))
        var cancelled = view.editing?.body
        XCTAssertEqual(cancelled?.text(), "12")
        view.doCommand(by: #selector(NSResponder.moveToEndOfLine(_:)))
        view.setMarkedText("a", selectedRange: NSRange(location: 1, length: 0), replacementRange: view.selectedRange())
        XCTAssertTrue(view.window?.makeFirstResponder(nil) == true)
        XCTAssertEqual(view.element(id: "amount")?.style.text, "12")
        XCTAssertEqual(view.runtime.value(of: "amount"), .string("12"))
        XCTAssertEqual(view.runtime.value(of: "changes"), .int(1))
        XCTAssertTrue(view.focusField(id: "amount"))
        view.doCommand(by: #selector(NSResponder.moveToEndOfLine(_:)))
        view.setMarkedText("5", selectedRange: NSRange(location: 1, length: 0), replacementRange: view.selectedRange())
        XCTAssertTrue(view.window?.makeFirstResponder(nil) == true)
        XCTAssertEqual(view.element(id: "amount")?.style.text, "125")
        XCTAssertEqual(view.runtime.value(of: "amount"), .string("125"))

        XCTAssertTrue(view.focusField(id: "pin"))
        view.insertText("34", replacementRange: view.selectedRange())
        view.insertText("a", replacementRange: view.selectedRange())
        var secure = view.editing?.body
        XCTAssertEqual(secure?.text(), "34")
        XCTAssertEqual(view.runtime.value(of: "pin"), .string("34"))
    }

    func testSubmitReplacementDoesNotEchoAnEditOrMoveAnUnchangedSelection() throws {
        let view = try make(lines: 1, source: Self.fixture("field-submit"))
        XCTAssertTrue(view.focusField(id: "title"))
        view.doCommand(by: #selector(NSResponder.insertNewline(_:)))
        var replaced = view.editing?.body
        XCTAssertEqual(replaced?.text(), "next")
        let selection = NSRange(location: 1, length: 2)
        view.doCommand(by: #selector(NSResponder.moveToBeginningOfLine(_:)))
        view.doCommand(by: #selector(NSResponder.moveRight(_:)))
        for _ in 0..<2 { view.doCommand(by: #selector(NSResponder.moveRightAndModifySelection(_:))) }
        view.doCommand(by: #selector(NSResponder.insertNewline(_:)))
        XCTAssertEqual(view.selectedRange(), selection)
        XCTAssertEqual(view.runtime.value(of: "changes"), .int(0))
    }

    func testTestRunnerSeesTheHeight() throws {
        let dir = try temporaryFolder()
        try ("state lines = 3\n" + Self.fixture("composer-edit")).write(to: dir.appendingPathComponent("composer.loom"), atomically: true, encoding: .utf8)
        try Self.fixture("composer-height.test").write(to: dir.appendingPathComponent("composer.test.loom"), atomically: true, encoding: .utf8)
        let report = try LoomDeveloperTools().test(dir.appendingPathComponent("composer.test.loom"))
        XCTAssertEqual(report.failed, 0, report.tests.compactMap(\.error).joined(separator: "\n"))
        XCTAssertEqual(report.passed, 1)
    }

    func testTypingInAFieldWithoutABindingRunsOnChange() throws {
        let view = try make(lines: 1, source: Self.fixture("unbound-field-change"))
        XCTAssertTrue(view.focusField(id: "free"))
        view.insertText("Ann", replacementRange: view.selectedRange())
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "seen"), .string("Ann"))
        var unbound = view.editing?.body
        XCTAssertEqual(unbound?.text(), "Ann")
    }

    func testLineBreaksPastedIntoAOneLineFieldBecomeSpaces() throws {
        let view = try make(lines: 1, source: Self.fixture("field-paste-lines"))
        let pasteboard = fieldPasteboard(self)
        func paste(_ text: String, into id: String) throws {
            pasteboard.clearContents()
            pasteboard.setString(text, forType: .string)
            XCTAssertTrue(view.focusField(id: id))
            view.paste(nil)
        }
        try paste("Anna\r\nMaria\n", into: "name")
        XCTAssertEqual(view.runtime.value(of: "name"), .string("Anna Maria"))
        try paste("1234\n", into: "pin")
        XCTAssertEqual(view.runtime.value(of: "pin"), .string("1234"))
        try paste("one\ntwo", into: "note")
        XCTAssertEqual(view.runtime.value(of: "note"), .string("one\ntwo"))
        try paste("\r\n", into: "name")
        XCTAssertEqual(view.runtime.value(of: "name"), .string("Anna Maria"))
    }
}
