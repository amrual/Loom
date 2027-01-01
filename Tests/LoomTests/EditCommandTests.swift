import LoomCore
import XCTest

final class EditCommandTests: XCTestCase {
    func testATextOfTheAppStaysEnglishWithoutATranslation() {
        XCTAssertEqual(LoomAppText("Key", "Word").text { _ in nil }, "Word")
        XCTAssertEqual(LoomAppText("Key", "Word").text { $0 }, "Word")
        XCTAssertEqual(LoomAppText("Key", "Word").text { _ in "" }, "")
        XCTAssertEqual(LoomAppText("Key", "Word").text { ["Key": "Wort"][$0] }, "Wort")
    }
}
