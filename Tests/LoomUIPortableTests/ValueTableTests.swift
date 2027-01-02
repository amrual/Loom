import XCTest
@testable import LoomUI

final class ValueTableTests: XCTestCase {
    func testAValueIsMadeOnceAMissingOneIsTriedAgainAndAFullTableStartsOver() {
        let table = LoomValueTable<String, Int>(limit: 2)
        var made: [String] = []
        func value(_ key: String, _ result: Int?) -> Int? { table.value(key) { made.append(key); return result } }
        XCTAssertNil(value("a", nil))
        XCTAssertEqual(value("a", 1), 1)
        XCTAssertEqual(value("b", 2), 2)
        XCTAssertEqual(value("a", nil), 1)
        XCTAssertEqual(made, ["a", "a", "b"])
        XCTAssertEqual(value("c", 3), 3)
        XCTAssertEqual(value("c", nil), 3)
        XCTAssertNil(value("b", nil))
        XCTAssertEqual(made, ["a", "a", "b", "c", "b"])
    }
}
