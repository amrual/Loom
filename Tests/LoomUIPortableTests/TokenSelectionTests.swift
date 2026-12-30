import LoomCore
@testable import LoomUI
import XCTest

final class TokenSelectionTests: XCTestCase {
    func testTokensComeFromRecordsAndPlainValues() {
        let list = LoomTokenFlow.read(.list([.record(["id": .int(7), "title": .string("Ann")]), .record(["name": .string("Bob")]), .string("Cid")]))
        XCTAssertEqual(list.map(\.id), [7, 1, 2]); XCTAssertEqual(list.map(\.title), ["Ann", "Bob", "Cid"])
        XCTAssertTrue(LoomTokenFlow.read(.null).isEmpty)
        let shared = LoomTokenFlow.read(.list([.record(["id": .int(7), "title": .string("Ann\nMarie")]), .record(["id": .int(7), "name": .string("Bob")]), .string("Cid"), .record([:])]))
        XCTAssertEqual(shared.map(\.id), [7, 7, 2, 3]); XCTAssertEqual(shared.map(\.title), ["Ann\nMarie", "Bob", "Cid", ""])
    }
}
