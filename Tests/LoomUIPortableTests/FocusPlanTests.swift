import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class FocusPlanTests: XCTestCase {
    private func element(_ source: String) throws -> Element {
        let runtime = LoomTestPage(document: try LoomCompiler.compile("state text = \"\"\nVStack { \(source) }"), trust: .app)
        return try XCTUnwrap(runtime.root.children.first)
    }

    func testTheFocusedFieldIsPublishedOncePerChange() throws {
        let named = try element("TextField(text: $text).id(\"name\")"), plain = try element("TextField(text: $text)")
        XCTAssertEqual(FocusPlan.published(named, after: ""), "name")
        XCTAssertNil(FocusPlan.published(named, after: "name"))
        XCTAssertEqual(FocusPlan.published(nil, after: "name"), "")
        XCTAssertNil(FocusPlan.published(nil, after: ""))
        XCTAssertNil(FocusPlan.published(plain, after: ""))
    }
}
