import XCTest
@testable import LoomCore

final class PropKeyFormatTests: XCTestCase {
    func testAPropKeyKeepsAPropAtItsSize() {
        XCTAssertEqual(MemoryLayout<PropKey>.size, 2)
        XCTAssertEqual(MemoryLayout<FontSpec>.size, 53)
    }
}
