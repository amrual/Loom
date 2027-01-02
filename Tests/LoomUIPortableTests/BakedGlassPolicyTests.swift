import LoomCore
@testable import LoomUI
import XCTest

final class BakedGlassPolicyTests: XCTestCase {
    func testNineSlice() {
        let key = LoomBakedGlassKey(dark: false, fill: [], radius: 8, scale: 1.5, shadow: true, border: false)
        XCTAssertTrue(key.shadow && !key.border && !key.dark)
        XCTAssertEqual(key.radius, 8)
        XCTAssertEqual(key.side, 33)
        XCTAssertEqual(key.pixelSize, 50)
        XCTAssertEqual(key.rect, CGRect(x: 8, y: 8, width: 17, height: 17))
        XCTAssertEqual(key.contentsCenter, CGRect(x: 16.0 / 33, y: 16.0 / 33, width: 1.0 / 33, height: 1.0 / 33))
    }
}
