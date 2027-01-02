import XCTest
@testable import LoomCore

final class TextFilterTests: XCTestCase {
    func testOriginalNewlinesAreKeptAndReplacementsCompareByByte() {
        XCTAssertTrue(LoomTextFilter.allows("[0-9]", "42\n"))
        XCTAssertTrue(LoomTextFilter.allows("[0-9]", "42\r\n"))
        XCTAssertFalse(LoomTextFilter.allows("[0-9]", "٤٢"))
        XCTAssertEqual(LoomTextFilter.admitted("٤٢", by: "[0-9]"), "42")
        XCTAssertEqual(LoomTextFilter.admitted("42\r\n", by: "[0-9]"), "42\r\n")
        XCTAssertFalse(LoomTextFilter.allows("[^\\n\\r]", "one\u{1}"))
        XCTAssertEqual(LoomTextFilter.admitted("one\u{1}", by: "[^\\n\\r]"), "one")
    }
}
