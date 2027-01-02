import LoomCore
@testable import LoomUI
import XCTest

final class HostedGlassPoolPolicyTests: XCTestCase {
    private typealias Policy = LoomHostedGlassPoolPolicy

    func testResolvedImageWinsOverOutline() {
        guard case .image("tile") = Policy.mask("tile", images: { $0 }, hasPath: true),
              case .outline = Policy.mask("tile", images: { _ -> String? in nil }, hasPath: true),
              case .none = Policy.mask(nil, images: { $0 }, hasPath: false) else { return XCTFail() }
    }

    func testOutlineShift() {
        let normal = Policy.shift(offset: 3, flipped: false, height: 20)
        let flipped = Policy.shift(offset: 3, flipped: true, height: 20)
        XCTAssertEqual([normal.scaleY, normal.x, normal.y], [1, 3, 3])
        XCTAssertEqual([flipped.scaleY, flipped.x, flipped.y], [-1, 3, 17])
    }
}
