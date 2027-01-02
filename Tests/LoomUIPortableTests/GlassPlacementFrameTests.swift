import LoomCore
@testable import LoomUI
import XCTest

final class GlassPlacementFrameTests: XCTestCase {
    func testPortableKeys() {
        let a = LoomGlassKey(dark: true, tint: [1, 0, 0, 0.5])
        let b = LoomGlassKey(dark: true, tint: [1, 0, 0, 0.5], shaped: true)
        XCTAssertNotEqual(a, b)
    }
}
