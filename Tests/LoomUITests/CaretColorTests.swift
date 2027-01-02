import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class CaretColorTests: LoomUITestCase {
    private func field(_ view: LoomMacPageView, _ placeholder: String) throws -> NSTextField {
        try XCTUnwrap(view.subviews.compactMap { $0 as? NSTextField }.first { $0.placeholderAttributedString?.string == placeholder })
    }

    func testCaretColorPaintsTheEditedFieldCursorAndFollowsTheTheme() throws {
        let view = try openPage("""
        state name = ""
        state code = ""
        VStack(spacing: 0) {
            TextField("Coloured", text: $code).caretColor(.red).fillWidth().id("coloured")
            TextField("Plain", text: $name).fillWidth().id("plain")
        }
        """, width: 320, height: 200, encoded: true)
        let window = keepWindow(view, style: [.titled])
        view.updateNow()
        XCTAssertEqual(view.element(id: "coloured")?.style.caretColor, ColorRef.token("red"))
        XCTAssertNil(view.element(id: "plain")?.style.caretColor)

        let coloured = try field(view, "Coloured")
        XCTAssertTrue(window.makeFirstResponder(coloured))
        let editor = try XCTUnwrap(coloured.currentEditor() as? NSTextView)
        XCTAssertEqual(editor.insertionPointColor.cgColor, view.theme.colorOrNil(.token("red")))

        let plain = try field(view, "Plain")
        XCTAssertTrue(window.makeFirstResponder(plain))
        let plainEditor = try XCTUnwrap(plain.currentEditor() as? NSTextView)
        XCTAssertNotEqual(plainEditor.insertionPointColor.cgColor, view.theme.colorOrNil(.token("red")))
    }

    func testThemeChangeRecoloursTheCursorOfTheFieldBeingEdited() throws {
        let view = try openPage("""
        state code = ""
        TextField("Code", text: $code).caretColor(.text).fillWidth()
        """, width: 320, height: 200, encoded: true)
        let window = keepWindow(view, style: [.titled])
        view.updateNow()

        let code = try field(view, "Code")
        XCTAssertTrue(window.makeFirstResponder(code))
        let editor = try XCTUnwrap(code.currentEditor() as? NSTextView)
        XCTAssertEqual(editor.insertionPointColor.cgColor, LoomTheme.light.colorOrNil(.token("text")))

        view.replaceTheme(.dark)
        XCTAssertEqual(editor.insertionPointColor.cgColor, LoomTheme.dark.colorOrNil(.token("text")))
    }
}
