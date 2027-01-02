import Foundation
import LoomCore
import LoomGeometry
import XCTest

final class EffectPlansTests: XCTestCase {
    func testUniformCornerRadius() {
        XCTAssertEqual(LoomCornerGeometry(topLeading: 0, topTrailing: 0, bottomLeading: 0, bottomTrailing: 0).uniform, 0)
        XCTAssertEqual(LoomCornerGeometry(topLeading: 8, topTrailing: 0, bottomLeading: 8, bottomTrailing: 0).uniform, 8)
        XCTAssertNil(LoomCornerGeometry(topLeading: 8, topTrailing: 4, bottomLeading: 0, bottomTrailing: 0).uniform)
    }

    func testPathPlacementAndMaskPlansHandleBoundsAndInvalidInputs() {
        let fitted = LoomPathPlacement.fit(CGRect(x: 10, y: 20, width: 40, height: 20), in: CGSize(width: 80, height: 80))
        XCTAssertEqual(fitted.a, 2, accuracy: 1e-6)
        XCTAssertEqual(fitted.d, 2, accuracy: 1e-6)
        XCTAssertEqual(fitted.tx, -20, accuracy: 1e-6)
        XCTAssertEqual(fitted.ty, -20, accuracy: 1e-6)
        XCTAssertEqual(LoomPathPlacement.fit(CGRect(x: 0, y: 0, width: 10, height: 10), in: .zero), .identity)
        XCTAssertEqual(LoomPathPlacement.fit(.zero, in: CGSize(width: 40, height: 40)), .identity)
        XCTAssertEqual(LoomPathPlacement.transform(boundingBox: CGRect(x: 0, y: 0, width: 10, height: 10), in: CGSize(width: 50, height: 50), contentMode: "original"), .identity)
        XCTAssertNotEqual(LoomPathPlacement.transform(boundingBox: CGRect(x: 0, y: 0, width: 10, height: 10), in: CGSize(width: 50, height: 50), contentMode: "fit"), .identity)
        let line = LoomPathPlacement.fit(CGRect(x: 5, y: 10, width: 20, height: 0), in: CGSize(width: 40, height: 20))
        for (value, expected) in [(line.a, 2), (line.d, 2), (line.tx, -10), (line.ty, -10)] as [(CGFloat, CGFloat)] { XCTAssertEqual(value, expected, accuracy: 1e-6) }

        XCTAssertNil(LoomPathOutlineSpec(["outline": .double(.infinity)]))
        XCTAssertEqual(LoomPathOutlineSpec(["outline": .list([.double(4), .double(-1), .double(.infinity), .double(2)]), "cap": .string("square"), "join": .string("round")]),
                       LoomPathOutlineSpec(["outline": .list([.double(4), .double(2)]), "cap": .string("square"), "join": .string("round")]))
    }
}
