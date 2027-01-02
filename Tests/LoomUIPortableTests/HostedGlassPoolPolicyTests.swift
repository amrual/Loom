import LoomCore
@testable import LoomUI
import XCTest

final class HostedGlassPoolPolicyTests: XCTestCase {
    private typealias Policy = LoomHostedGlassPoolPolicy

    func testClipRadiusFitsTheSmallerSide() {
        let target = CGSize(width: 20, height: 40)
        XCTAssertEqual(Policy.clipRadius(18, size: target, clip: true), 10)
        XCTAssertEqual(Policy.clipRadius(3, size: target, clip: true), 3)
        XCTAssertEqual(Policy.clipRadius(18, size: target, clip: false), 0)
    }

    func testResolvedImageWinsOverOutline() {
        let value = Value.record(["image": .string("tile")])
        guard case .image("tile") = Policy.mask(value, images: { $0 }, hasPath: true),
              case .outline = Policy.mask(value, images: { _ -> String? in nil }, hasPath: true),
              case .none = Policy.mask(.null, images: { $0 }, hasPath: false) else { return XCTFail() }
    }

    func testOutlineShift() {
        let normal = Policy.shift(offset: 3, flipped: false, height: 20)
        let flipped = Policy.shift(offset: 3, flipped: true, height: 20)
        XCTAssertEqual([normal.scaleY, normal.x, normal.y], [1, 3, 3])
        XCTAssertEqual([flipped.scaleY, flipped.x, flipped.y], [-1, 3, 17])
    }
}
