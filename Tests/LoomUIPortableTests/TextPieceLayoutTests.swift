@testable import LoomCore
import XCTest
@testable import LoomUI

final class TextPieceLayoutTests: XCTestCase {
    func testARangeNeedsTwoBoundsWithinTheLimit() {
        XCTAssertEqual(TextPieceRange(.list([.int(2), .int(5)])), TextPieceRange(from: 2, to: 5))
        XCTAssertNotNil(TextPieceRange(.list([.int(0), .int(TextPieceRange.limit)])))
        for value: Value in [.null, .int(1), .list([.int(1)]), .list([.int(0), .int(TextPieceRange.limit + 1)])] {
            XCTAssertNil(TextPieceRange(value))
        }
    }

    func testARangeIgnoresTheSmallestInteger() {
        XCTAssertNil(TextPieceRange(.list([.int(.min), .int(3)])))
        XCTAssertNil(TextPieceRange(.list([.int(0), .int(.min)])))
        XCTAssertNil(TextPieceRange(.list([.int(-TextPieceRange.limit - 1), .int(3)])))
        XCTAssertEqual(TextPieceRange(.list([.int(-TextPieceRange.limit), .int(3)])), TextPieceRange(from: -TextPieceRange.limit, to: 3))
    }
}
