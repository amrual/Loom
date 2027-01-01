import LoomCore
@testable import LoomUI
import XCTest

final class GlassPlacementFrameTests: XCTestCase {
    func testGlassMetricsAndPortableKeys() {
        let small = LoomGlassMetrics.metrics(CGSize(width: 40, height: 80))
        XCTAssertEqual(small.bleed, 14, accuracy: 1e-6)
        XCTAssertEqual(small.refraction, -20, accuracy: 1e-6)
        XCTAssertEqual(small.refractionHeight, 10, accuracy: 1e-6)

        let large = LoomGlassMetrics.metrics(CGSize(width: 300, height: 200))
        XCTAssertEqual(large.bleed, 70, accuracy: 1e-6)
        XCTAssertEqual(large.refraction, -60, accuracy: 1e-6)
        XCTAssertEqual(large.refractionHeight, 20, accuracy: 1e-6)

        let a = LoomGlassKey(dark: true, tint: [1, 0, 0, 0.5])
        let b = LoomGlassKey(dark: true, tint: [1, 0, 0, 0.5], shaped: true)
        XCTAssertNotEqual(a, b)
    }
}
