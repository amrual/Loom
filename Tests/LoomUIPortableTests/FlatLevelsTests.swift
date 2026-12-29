import Foundation
@testable import LoomUI
import XCTest

final class FlatLevelsTests: XCTestCase {
    func testWithoutLiftedViewsNothingIsMeasured() {
        var levels = FlatLevels()
        func measured() -> CGRect {
            XCTFail("the frame was not needed")
            return .zero
        }
        XCTAssertEqual(levels.level(of: measured()), 0)
    }
}
