import Foundation
import XCTest
@testable import LoomUI

final class InkPixelsTests: XCTestCase {
    private func box(_ left: CGFloat, _ top: CGFloat, _ right: CGFloat, _ bottom: CGFloat, pad: Int = 0) -> InkPixelBox {
        InkPixelBox(x: InkPixelSpan(from: left, to: right, pad: pad), y: InkPixelSpan(from: top, to: bottom, pad: pad))
    }

    func testPartlyCoveredPixelsCountOnBothSidesOfZero() {
        let span = InkPixelSpan(from: -1.25, to: 4.1, pad: 2)
        XCTAssertEqual(span.start, -4)
        XCTAssertEqual(span.end, 7)
        XCTAssertEqual(span.length, 11)
        XCTAssertEqual(InkPixelSpan(from: 3, to: 5, pad: 0).length, 2)
    }

    func testMarginIsTheSmallerFreeSideSoTheCropStaysCentred() {
        XCTAssertEqual(InkPixelSpan(from: 10, to: 60, pad: 3).margin(in: 100), 7)
        XCTAssertEqual(InkPixelSpan(from: 30, to: 90, pad: 3).margin(in: 100), 7)
        XCTAssertEqual(InkPixelSpan(from: -5, to: 60, pad: 0).margin(in: 100), 0)
        XCTAssertEqual(InkPixelSpan(from: 30, to: 120, pad: 0).margin(in: 100), 0)
    }

    func testMarginNeverRemovesTheWholeSide() {
        XCTAssertNil(InkPixelSpan(from: 5, to: 5, pad: 0).margin(in: 10))
        XCTAssertEqual(InkPixelSpan(from: 5, to: 5, pad: 1).margin(in: 10), 4)
        XCTAssertNil(InkPixelSpan(from: 0, to: 0, pad: 0).margin(in: 0))
    }

    func testMarginsNeedOneSideToCrop() throws {
        let crop = try XCTUnwrap(box(0, 20, 100, 30).margins(width: 100, height: 50))
        XCTAssertEqual(crop.x, 0)
        XCTAssertEqual(crop.y, 20)
        XCTAssertNil(box(0, 0, 100, 50).margins(width: 100, height: 50))
        XCTAssertNil(box(50, 10, 50, 40).margins(width: 100, height: 50))
    }

    func testAtlasCellHasTheSizeOfTheFrameInPixels() {
        let glyph = box(-1.5, 4.5, 5.5, 11.5, pad: 2)
        XCTAssertEqual(glyph.frame(scale: 2), CGRect(x: -2, y: 1, width: 6, height: 6))
    }
}
