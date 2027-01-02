@testable import LoomCore
import XCTest

final class SurfaceAndMaterialRulesTests: XCTestCase {
    func testMaterialKindsAndBlurLimits() {
        XCTAssertEqual(LoomMaterialKind.allCases.count, 9)
        XCTAssertTrue(LoomMaterialKind.light.isFull)
        XCTAssertTrue(LoomMaterialKind.dark.isFull)
        XCTAssertTrue(LoomMaterialKind.ultraDark.isFull)
        XCTAssertTrue(LoomMaterialKind.menu.isFull)
        XCTAssertTrue(LoomMaterialKind.selection.isFull)
        XCTAssertFalse(LoomMaterialKind.window.isFull)
        XCTAssertFalse(LoomMaterialKind.hudWindow.isFull)
        XCTAssertFalse(LoomMaterialKind.titlebar.isFull)
        XCTAssertFalse(LoomMaterialKind.popover.isFull)
    }
}
