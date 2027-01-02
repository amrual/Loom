import XCTest
import LoomCore
@testable import LoomUI

final class UserPreludePolicyTests: XCTestCase {
    func testPackingPreservesUTF8AndTaggedDigests() {
        let source = String(repeating: "Привет 🌍\n", count: 512)
        let text = LoomPreludeText(source)
        let digest = text.digest(after: "a")
        XCTAssertEqual(text.byteCount, source.utf8.count)
        XCTAssertEqual(text.residentBytes, text.byteCount)
        text.pack()
        text.pack()
        XCTAssertEqual(text.text, source)
        XCTAssertEqual(text.bytes, Data(source.utf8))
        XCTAssertEqual(text.digest(after: "a"), digest)
        XCTAssertEqual(text.digest(after: "b"), LoomPreludeText(source).digest(after: "b"))
        XCTAssertNotEqual(text.digest(after: "b"), digest)
        #if canImport(Darwin)
        if #available(macOS 10.15, *) {
            XCTAssertTrue(text.isPacked)
            XCTAssertLessThan(text.residentBytes, text.byteCount)
        }
        #else
        XCTAssertFalse(text.isPacked)
        XCTAssertEqual(text.residentBytes, text.byteCount)
        #endif
    }
}
