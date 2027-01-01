@testable import LoomCore
import XCTest

final class SurfaceAndMaterialRulesTests: XCTestCase {
    func testBlendModesMatchDesktopAndUIRules() {
        XCTAssertEqual(LoomBlendMode.modeNames.count, 19)
        XCTAssertEqual(LoomBlendMode.desktopMode("multiply")?.index, 1)
        XCTAssertEqual(LoomBlendMode.desktopMode("multiply")?.linear, true)
        XCTAssertEqual(LoomBlendMode.desktopMode("multiplyBlendMode")?.index, 1)
        XCTAssertEqual(LoomBlendMode.desktopMode("multiplyBlendMode")?.linear, false)
        XCTAssertEqual(LoomBlendMode.desktopMode("plusL")?.index, 17)
        XCTAssertEqual(LoomBlendMode.desktopMode("plusL")?.linear, false)
        XCTAssertEqual(LoomBlendMode.desktopMode("plusD")?.index, 16)
        XCTAssertEqual(LoomBlendMode.desktopMode("plusD")?.linear, false)
        XCTAssertNil(LoomBlendMode.desktopMode("sourceIn"))
        XCTAssertNil(LoomBlendMode.desktopMode("unknown"))
        XCTAssertNil(LoomBlendMode.desktopLayerFilter("multiply"))
        XCTAssertNil(LoomBlendMode.desktopLayerFilter("plusFoo"))
        XCTAssertEqual(LoomBlendMode.desktopLayerFilter("plusL")?.index, 17)
        XCTAssertEqual(LoomBlendMode.desktopLayerFilter("softLightBlendMode")?.index, 8)
    }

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
