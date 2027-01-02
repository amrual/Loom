import Foundation
@testable import LoomUI
import XCTest

final class TextFieldRulesTests: XCTestCase {
    func testTheLineCountStaysBetweenOneAndTheLimit() {
        func lines(_ height: CGFloat, _ lineHeight: CGFloat = 16, limit: Int = 4) -> Int {
            LoomFieldLines.count(filling: height, lineHeight: lineHeight, limit: limit)
        }
        XCTAssertEqual(lines(0), 1)
        XCTAssertEqual(lines(32), 2)
        XCTAssertEqual(lines(33), 2)
        XCTAssertEqual(lines(160), 4)
        XCTAssertEqual(lines(48, limit: 0), 1)
        XCTAssertEqual(lines(3, 0), 3)
    }
}
