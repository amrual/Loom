@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class ReturnKeyTests: XCTestCase {
    func testReturnAndEscapeInAFieldOfAPage() throws {
        let document = try LoomCompiler.compile(twoFields)
        let size = CGSize(width: 300, height: 160)
        let screen = try Screen(document: document, title: "", size: size, state: [:])
        func type(_ text: String, into id: String) throws {
            let field = try XCTUnwrap(find(screen, id))
            screen.click(screen.window(field).apply(CGPoint(x: field.frame.width / 2, y: 8)))
            screen.edit(0, session: 0, range: nil, text: text, selected: nil)
        }
        func text(_ name: String) -> String? { screen.runtime.value(of: name)?.text }
        _ = try captureData(size, frame: { screen.frame(size, scale: $0, time: 0) }, step: { step in
            if step == 0 {
                screen.click(CGPoint(x: 150, y: 80))
                return true
            }
            #if os(Linux) || os(Windows)
            XCTAssertTrue(screen.drawsRustPage)
            #endif
            do {
                try type("one", into: "note")
                screen.key("enter", modifiers: 0)
                screen.key("enter", modifiers: 0) { true }
                try type("two", into: "draft")
                screen.key("enter", modifiers: 0)
                XCTAssertEqual(text("draft"), "two")
                screen.key("enter", modifiers: 1)
                screen.key("escape", modifiers: 0)
                screen.key("backspace", modifiers: 0)
            } catch { XCTFail("\(error)") }
            return false
        })
        XCTAssertEqual(text("note"), "one")
        XCTAssertEqual(text("draft"), "two\n")
    }
}
