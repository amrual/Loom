import XCTest
@testable import LoomUI

final class GlassPlacementCurveTests: XCTestCase {
    func testGeometryPathRecognition() {
        XCTAssertTrue(LoomGlassPlacementCurve.isGeometryPath("position"))
        XCTAssertTrue(LoomGlassPlacementCurve.isGeometryPath("position.x"))
        XCTAssertTrue(LoomGlassPlacementCurve.isGeometryPath("bounds"))
        XCTAssertTrue(LoomGlassPlacementCurve.isGeometryPath("bounds.size.width"))
        XCTAssertFalse(LoomGlassPlacementCurve.isGeometryPath("opacity"))
        XCTAssertFalse(LoomGlassPlacementCurve.isGeometryPath("transform.scale"))
    }
}
