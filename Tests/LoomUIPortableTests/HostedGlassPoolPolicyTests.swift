import LoomCore
@testable import LoomUI
import XCTest

final class HostedGlassPoolPolicyTests: XCTestCase {
    private typealias Policy = LoomHostedGlassPoolPolicy

    func testPoolKeysAndCapacity() {
        XCTAssertEqual(Policy.poolKey(appearance: nil, forceBlur: false), "")
        XCTAssertEqual(Policy.poolKey(appearance: "dark", forceBlur: true), "dark#blur")
        XCTAssertTrue(Policy.allowsReuse(nil))
        XCTAssertTrue(Policy.allowsReuse(.int(0)))
        XCTAssertFalse(Policy.allowsReuse(.bool(false)))
        XCTAssertFalse(Policy.canRecycle(reuse: .bool(false), count: 0))
        XCTAssertTrue(Policy.canRecycle(reuse: .bool(true), count: 7))
        XCTAssertFalse(Policy.canRecycle(reuse: nil, count: 8))
    }

    func testLastExactMatchBeforeTintBeforeMostRecent() {
        let pool = ["red1", "red1", "red2", "blue"]
        func index(_ spec: String, _ tint: String) -> Int? {
            Policy.reuseIndex(in: pool, matchesSpec: { $0 == spec }, matchesTint: { $0.hasPrefix(tint) })
        }
        XCTAssertEqual(index("red1", "red"), 1)
        XCTAssertEqual(index("red3", "red"), 2)
        XCTAssertEqual(index("green", "green"), 3)
        XCTAssertNil(Policy.reuseIndex(in: [String](), matchesSpec: { _ in true }, matchesTint: { _ in true }))
    }

    func testBlendingFastPath() {
        XCTAssertTrue(Policy.canSkip(blends: true, sameGeneration: true, sameRadius: true, sameBackdrop: true))
        for i in 0..<4 {
            XCTAssertFalse(Policy.canSkip(blends: i != 0, sameGeneration: i != 1, sameRadius: i != 2, sameBackdrop: i != 3))
        }
    }

    func testOnlyBlendingDefersSizeChanges() {
        for blends in [true, false] {
            XCTAssertEqual(Policy.needsUpdate(blends: blends, resized: true, specChanged: false, generationChanged: false), !blends)
            XCTAssertFalse(Policy.needsUpdate(blends: blends, resized: false, specChanged: false, generationChanged: false))
            XCTAssertTrue(Policy.needsUpdate(blends: blends, resized: false, specChanged: true, generationChanged: false))
            XCTAssertTrue(Policy.needsUpdate(blends: blends, resized: false, specChanged: false, generationChanged: true))
        }
    }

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
