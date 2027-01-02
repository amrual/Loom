import XCTest
import LoomGeometry
@testable import LoomUI

final class RevealRuntimePlanTests: XCTestCase {
    func testOffsetAndAnchorCalculations() {
        XCTAssertEqual(LoomRevealRuntimePlan.defaultRasterScale, 2)
        XCTAssertEqual(LoomRevealRuntimePlan.fallbackFocusAlpha, 0.4)
    }
}
