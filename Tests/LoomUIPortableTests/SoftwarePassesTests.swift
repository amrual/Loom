import Foundation
import LoomCore
import XCTest
@testable import LoomUI

final class SoftwarePassesTests: XCTestCase {
    func testBitmapRejectsInvalidDimensionsAndRowStrides() {
        for (width, height, stride) in [(0, 1, 0), (Int.max, 2, 4), (1, 2, 3), (1, 1, -1), (1, 2, Int.max)] {
            XCTAssertNil(LoomSoftwarePasses.blurred(Data(count: 8), width: width, height: height, stride: stride,
                                                    passes: [], size: .zero, scale: 1))
        }
    }

    func testDownscaleFactorStopsAtSigmaLimitOrSmallestDimension() {
        XCTAssertEqual(LoomSoftwarePasses.downscaleFactor(largestRadius: 16, width: 64, height: 16, scale: 1), 1)
        XCTAssertEqual(LoomSoftwarePasses.downscaleFactor(largestRadius: 16, width: 64, height: 16, scale: 2), 2)
        XCTAssertEqual(LoomSoftwarePasses.downscaleFactor(largestRadius: 100, width: 64, height: 16, scale: 1), 8)
        XCTAssertEqual(LoomSoftwarePasses.downscaleFactor(largestRadius: 100, width: 64, height: 3, scale: 1), 1)
    }

    func testBlurPassesRejectNamedShaders() {
        let pixels = Data([12, 0, 0, 255, 0, 30, 0, 255])
        let left = LoomShaderPass(name: nil, radius: 0, scale: 1, within: SIMD4(0, 0, 1, 1))
        func run(_ passes: [LoomShaderPass]) -> Data? {
            LoomSoftwarePasses.blurred(pixels, width: 2, height: 1, stride: 8, passes: passes, size: CGSize(width: 2, height: 1), scale: 1)
        }
        XCTAssertNil(run([left, LoomShaderPass(name: "grayscale", radius: 0, scale: 1)]))
    }
}
