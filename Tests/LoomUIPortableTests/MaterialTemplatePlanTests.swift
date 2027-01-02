import XCTest
import LoomGeometry
@testable import LoomUI

final class MaterialTemplatePlanTests: XCTestCase {
    func testMaterialRawValueMapping() {
        XCTAssertEqual(LoomMaterialTemplatePlan.materialRawValue(named: "window", hudWindowRaw: 13, titlebarRaw: 3, menuRaw: 5, popoverRaw: 6, selectionRaw: 4), 0)
        XCTAssertEqual(LoomMaterialTemplatePlan.materialRawValue(named: "light", hudWindowRaw: 13, titlebarRaw: 3, menuRaw: 5, popoverRaw: 6, selectionRaw: 4), 1)
        XCTAssertEqual(LoomMaterialTemplatePlan.materialRawValue(named: "dark", hudWindowRaw: 13, titlebarRaw: 3, menuRaw: 5, popoverRaw: 6, selectionRaw: 4), 2)
        XCTAssertEqual(LoomMaterialTemplatePlan.materialRawValue(named: "ultraDark", hudWindowRaw: 13, titlebarRaw: 3, menuRaw: 5, popoverRaw: 6, selectionRaw: 4), 9)
        XCTAssertEqual(LoomMaterialTemplatePlan.materialRawValue(named: "hudWindow", hudWindowRaw: 13, titlebarRaw: 3, menuRaw: 5, popoverRaw: 6, selectionRaw: 4), 13)
        XCTAssertNil(LoomMaterialTemplatePlan.materialRawValue(named: "hudWindow", hudWindowRaw: nil, titlebarRaw: 3, menuRaw: 5, popoverRaw: 6, selectionRaw: 4))
        XCTAssertEqual(LoomMaterialTemplatePlan.materialRawValue(named: "titlebar", hudWindowRaw: 13, titlebarRaw: 3, menuRaw: 5, popoverRaw: 6, selectionRaw: 4), 3)
        XCTAssertEqual(LoomMaterialTemplatePlan.materialRawValue(named: "menu", hudWindowRaw: 13, titlebarRaw: 3, menuRaw: 5, popoverRaw: 6, selectionRaw: 4), 5)
        XCTAssertEqual(LoomMaterialTemplatePlan.materialRawValue(named: "popover", hudWindowRaw: 13, titlebarRaw: 3, menuRaw: 5, popoverRaw: 6, selectionRaw: 4), 6)
        XCTAssertEqual(LoomMaterialTemplatePlan.materialRawValue(named: "selection", hudWindowRaw: 13, titlebarRaw: 3, menuRaw: 5, popoverRaw: 6, selectionRaw: 4), 4)
        XCTAssertNil(LoomMaterialTemplatePlan.materialRawValue(named: "unknown", hudWindowRaw: 13, titlebarRaw: 3, menuRaw: 5, popoverRaw: 6, selectionRaw: 4))
    }

    func testFullAndKeepsWholeViewRules() {
        XCTAssertTrue(LoomMaterialTemplatePlan.isFull(material: 1, menuRaw: 5, selectionRaw: 4))
        XCTAssertTrue(LoomMaterialTemplatePlan.isFull(material: 2, menuRaw: 5, selectionRaw: 4))
        XCTAssertTrue(LoomMaterialTemplatePlan.isFull(material: 9, menuRaw: 5, selectionRaw: 4))
        XCTAssertTrue(LoomMaterialTemplatePlan.isFull(material: 5, menuRaw: 5, selectionRaw: 4))
        XCTAssertTrue(LoomMaterialTemplatePlan.isFull(material: 4, menuRaw: 5, selectionRaw: 4))
        XCTAssertFalse(LoomMaterialTemplatePlan.isFull(material: 6, menuRaw: 5, selectionRaw: 4))

        XCTAssertFalse(LoomMaterialTemplatePlan.keepsWholeView(inactive: false, behindWindow: false, isFull: false))
        XCTAssertTrue(LoomMaterialTemplatePlan.keepsWholeView(inactive: true, behindWindow: false, isFull: false))
        XCTAssertTrue(LoomMaterialTemplatePlan.keepsWholeView(inactive: false, behindWindow: true, isFull: false))
        XCTAssertTrue(LoomMaterialTemplatePlan.keepsWholeView(inactive: false, behindWindow: false, isFull: true))
    }

    func testUnpremultipliedOpaqueSRGB() {
        XCTAssertNil(LoomMaterialTemplatePlan.unpremultipliedOpaqueSRGB(r: 100, g: 100, b: 100, a: 0))
        let color = LoomMaterialTemplatePlan.unpremultipliedOpaqueSRGB(r: 128, g: 64, b: 0, a: 128)
        XCTAssertNotNil(color)
        if let color {
            XCTAssertEqual(color.red, 1.0, accuracy: 0.001)
            XCTAssertEqual(color.green, 0.5, accuracy: 0.01)
            XCTAssertEqual(color.blue, 0.0, accuracy: 0.001)
            XCTAssertEqual(color.alpha, 1.0, accuracy: 0.001)
        }
    }
}
