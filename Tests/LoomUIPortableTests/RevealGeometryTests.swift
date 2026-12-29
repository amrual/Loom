import XCTest
@testable import LoomUI

final class RevealGeometryTests: XCTestCase {
    func testFarRevealCurveOvershootsAndClampsEndpoints() {
        XCTAssertEqual(LoomRevealCurveMath.far.progress(-0.2), 0)
        XCTAssertEqual(LoomRevealCurveMath.far.progress(0), 0)
        XCTAssertGreaterThan(LoomRevealCurveMath.far.progress(0.5), 0.7)
        XCTAssertEqual(LoomRevealCurveMath.far.progress(1), 1)
        XCTAssertEqual(LoomRevealCurveMath.far.progress(1.5), 1)
    }
}
