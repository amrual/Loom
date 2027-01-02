import Foundation
import LoomGeometry
import XCTest
@testable import LoomCore
@testable import LoomUI

final class PortableNumericBoundsTests: XCTestCase {
    func testFieldLinesClampBeforeIntConversion() {
        XCTAssertEqual(LoomFieldLines.count(filling: .greatestFiniteMagnitude, lineHeight: 16, limit: 5), 5)
        XCTAssertEqual(LoomFieldLines.count(filling: .infinity, lineHeight: 16, limit: 5), 5)
        XCTAssertEqual(LoomFieldLines.count(filling: .nan, lineHeight: 16, limit: 5), 1)

    }
}
