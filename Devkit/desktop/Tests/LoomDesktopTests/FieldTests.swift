@testable import LoomDesktop
@_spi(LoomDesktop) @testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class FieldTests: DesktopTextTestCase {
    private func nameScreen(width: CGFloat = 300) throws -> Screen {
        try open(#"VStack { TextField("Name").id("name") }"#, size: CGSize(width: width, height: 100))
    }

    private func focusedField(_ screen: Screen, _ id: String, afterFocus: () -> Void = {}) throws -> TypedField {
        XCTAssertTrue(screen.focus(on: id))
        screen.frame(screen.size, scale: 1, time: 0)
        afterFocus()
        return try XCTUnwrap(screen.typing)
    }

    private func tabForm(middleHidden: Bool, focusable: Bool) throws -> Screen {
        try open("""
        state hidden = \(middleHidden)
        state include = \(focusable)
        VStack {
            TextField("First").id("first")
            VStack { TextField("Middle").id("middle").focusable(\(focusable)) }.hidden(hidden)
            VStack { TextField("Last").id("last") }.focusable(include)
        }
        """, size: CGSize(width: 300, height: 200))
    }

    private func tab(_ screen: Screen, back: Bool = false) -> String? {
        screen.key("tab", modifiers: back ? 1 : 0)
        return screen.accessNodes().first(where: \.focused)?.label
    }

    func testAGrowingFieldIsAsTallAsTheLinesItDraws() throws {
        for padding in ["", ".padding(leading: 30)", ".padding(h: 16)"] {
            for width in stride(from: 120, through: 200, by: 2) {
                let screen = try open("""
                state note = "hello wonderful world of things"
                VStack { TextField("Note", text: $note).lineLimit(4)\(padding).id("note").frame(width: \(width)) }
                """, size: CGSize(width: 300, height: 200))
                let rows = try focusedField(screen, "note").rows(), field = try element(screen, "note")
                XCTAssertEqual(field.frame.height, LoomFieldLine.fieldHeight(lines: rows.count, advance: screen.fieldFont(field).line.advance), "\(width) \(padding)")
            }
        }
    }

    func testAHostSetsTheInsetOfSingleLineFields() throws {
        let document = try LoomCompiler.compile("""
        state code = "+44"
        VStack(alignment: .leading, spacing: 0) {
            TextField("", text: $code).id("code").frame(width: 34, height: 28)
            TextField("", text: $code).lineLimit(3).id("note").frame(width: 34, height: 40)
        }
        """)
        for (inset, start) in [(nil, 10.0), (0, 2), (4, 6)] as [(CGFloat?, Double)] {
            let screen = try Screen(document: document, title: "", size: CGSize(width: 100, height: 80), state: [:])
            if let inset { screen.textFieldInset = inset }
            screen.frame(screen.size, scale: 1, time: 0)
            func caret(_ id: String, at offset: Int, after key: String) throws -> Double {
                let e = try element(screen, id), field = try focusedField(screen, id) { screen.key(key, modifiers: 0) }
                screen.frame(screen.size, scale: 1, time: 0)
                return Double(try field.caret(offset).minX - screen.window(e).apply(.zero).x)
            }
            XCTAssertEqual(try caret("code", at: 0, after: "home"), start)
            XCTAssertEqual(try caret("note", at: 0, after: "home"), 10)
            let end = try caret("code", at: 3, after: "end")
            XCTAssertLessThanOrEqual(end, 32 - start)
            XCTAssertEqual(end < 32 - start, start == 2, "\(end)")
        }
    }
}
