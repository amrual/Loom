import XCTest
import LoomGeometry
@testable import LoomUI

final class IconImagePlanTests: XCTestCase {
    private func step(width: Int = 24, height: Int = 20, bits: Int = 8, isRGB: Bool = true, matches: Bool = false, opaque: Bool = false,
                      device: Bool = false, sRGB: Bool = false) -> LoomIconDisplayStep {
        LoomIconDisplayStep(width: width, height: height, bitsPerComponent: bits, isRGB: isRGB, matchesDisplay: matches, isOpaque: opaque,
                            isDeviceRGB: device, displayIsSRGB: sRGB)
    }

    func testAnIconThatNeedsNoOtherColorsIsKept() {
        for kept in [step(matches: true), step(isRGB: false), step(bits: 16), step(width: 0), step(height: 0),
                     step(matches: true, device: true, sRGB: true), step(bits: 16, device: true, sRGB: true)] {
            XCTAssertEqual(kept, .keep)
        }
    }

    func testOnlyADeviceIconOnAnSRGBDisplayIsRelabelled() {
        for opaque in [true, false] {
            XCTAssertEqual(step(opaque: opaque, device: true, sRGB: true), .relabel)
            XCTAssertEqual(step(opaque: opaque, device: true), .redraw(opaque: opaque))
            XCTAssertEqual(step(opaque: opaque, sRGB: true), .redraw(opaque: opaque))
            XCTAssertEqual(step(opaque: opaque), .redraw(opaque: opaque))
        }
    }
}
