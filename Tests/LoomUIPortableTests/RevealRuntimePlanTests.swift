import XCTest
import LoomGeometry
@testable import LoomUI

final class RevealRuntimePlanTests: XCTestCase {
    func testOffsetAndAnchorCalculations() {
        XCTAssertEqual(LoomRevealRuntimePlan.defaultRasterScale, 2)
        XCTAssertEqual(LoomRevealRuntimePlan.fallbackFocusAlpha, 0.4)
        XCTAssertEqual(LoomRevealRuntimePlan.revealContentOffset(rowMinY: 120, scrollMinY: 20, scrollOffsetY: 50), 150)
    }
}
