@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore

final class PageFieldTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 300, height: 400) }

    private func page(_ body: String) throws -> Screen { try open("state note = \"one two three\"\nstate other = \"abc def\"\nstate code = \"\"\nVStack { \(body) }") }

    private func draw(_ screen: Screen) { screen.frame(size, scale: 1, time: 0) }

    private func typing(_ screen: Screen, _ id: String, line: UInt = #line) throws -> TypedField {
        XCTAssertEqual(screen.rustFieldElement?.style.id, id, line: line)
        return try XCTUnwrap(screen.typing, line: line)
    }

    private let kinds = ["TextField(\"Note\", text: $note)", "TextField(\"Note\", text: $note).lineLimit(4)", "SearchField(\"Find\", text: $note)"]

    func testAFieldFocusedBeforeTheFirstPictureIsEditedByThePage() throws {
        for kind in kinds {
            let screen = try make("state note = \"one\"\nVStack { TextField(\"First\").id(\"first\"); \(kind).id(\"note\").fillWidth() }")
            XCTAssertTrue(screen.focus(on: "note"), kind)
            for _ in 0..<2 { draw(screen) }
            let field = try typing(screen, "note")
            screen.type("x")
            draw(screen)
            XCTAssertEqual(field.edit.text, "onex", kind)
            XCTAssertEqual(screen.runtime.value(of: "note")?.text, "onex", kind)
        }
    }

    func testEveryKindOfFieldIsTypedInThePage() throws {
        for body in ["TextField(\"Key\", text: $note).secure()", "TextField(\"Key\").secretField(\"kept\")", "CodeField(count: 5, code: $code)", "TokenField(\"To\", text: $note, tokens: [])"] {
            let screen = try page("\(body).id(\"key\").fillWidth()")
            XCTAssertTrue(screen.focus(on: "key"))
            draw(screen)
            XCTAssertEqual(screen.rustFieldElement?.style.id, "key", body)
            screen.type("7")
            draw(screen)
            XCTAssertEqual(screen.typing?.edit.text.hasSuffix("7") == true || screen.runtime.value(of: "code") == "7", true, body)
        }
    }
}
