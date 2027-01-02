import Foundation
import XCTest
import LoomApp; @testable import LoomCore
@testable import LoomUI

final class LinearGrayPixelTests: XCTestCase {
    #if !canImport(CoreGraphics)
    func testPortableImageKeepsItsDimensionsStrideAndOriginalBytes() throws {
        let input: [UInt8] = [0, 0, 128, 128, 1, 2, 3, 4, 0, 255, 0, 255, 5, 6, 7, 8]
        let image = try XCTUnwrap(LoomPixelImage(width: 1, height: 2, bytesPerRow: 8, pixels: input))
        let gray = LoomLinearGray.image(image)
        XCTAssertEqual(gray.width, 1)
        XCTAssertEqual(gray.height, 2)
        XCTAssertEqual(gray.bytesPerRow, 8)
        XCTAssertEqual(gray.pixels, [65, 65, 65, 128, 1, 2, 3, 4, 220, 220, 220, 255, 5, 6, 7, 8])
        XCTAssertEqual(image.pixels, input)
    }
    #endif
}
