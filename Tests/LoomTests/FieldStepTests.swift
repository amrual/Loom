@testable import LoomCore
import XCTest

final class FieldStepTests: XCTestCase {
    func testOnlyTallNonsecureTextFieldsTakeLines() {
        let field = Element(node: 0, kind: .textField)
        XCTAssertFalse(LoomFieldStep.takesLines(field))
        field.storedStyle.lineLimit = 1
        XCTAssertFalse(LoomFieldStep.takesLines(field))
        field.storedStyle.lineLimit = 2
        XCTAssertTrue(LoomFieldStep.takesLines(field))
        field.storedStyle.secure = true
        XCTAssertFalse(LoomFieldStep.takesLines(field))
        let search = Element(node: 0, kind: .searchField)
        search.storedStyle.lineLimit = 2
        XCTAssertFalse(LoomFieldStep.takesLines(search))
    }
}
