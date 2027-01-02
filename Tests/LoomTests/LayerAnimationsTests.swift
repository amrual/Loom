import Foundation
import LoomCore
import LoomCoreAnimation
import LoomGeometry
import XCTest

final class LayerAnimationsTests: XCTestCase {
    func testEveryKindOfPropertyHasAValue() {
        let blue = LoomColor.loomSRGB(red: 0, green: 0, blue: 1, alpha: 1), move = LoomTransform(translationX: 10, y: 4)
        let cases: [(Any, LoomAnimatedValue)] = [
            (3, .number(3)), (Float(1), .number(1)), (2.0, .number(2)), (CGPoint(x: 0, y: 4), .point(CGPoint(x: 0, y: 4))), (CGSize(width: 2, height: 0), .size(CGSize(width: 2, height: 0))),
            (CGRect(x: 0, y: 0, width: -10, height: 0), .rect(CGRect(x: 0, y: 0, width: -10, height: 0))), (blue, .color(blue)), (move, .transform(LoomTransform3D(affine: move))),
            ([0.0, 1], .numbers([0, 1])), ([blue, blue], .colors([blue, blue])),
        ]
        for (value, expected) in cases { XCTAssertEqual(LoomAnimatedValue(value), expected) }
        XCTAssertNil(LoomAnimatedValue("text"))
    }

    func testSpringsSettleAsInCoreAnimation() {
        let measured: [(Double, Double, Double, Double)] = [
            (1, 100, 10, 1.4727003346780927), (1, 157.9, 25.13, 0.9062537844901495), (3, 1000, 500, 0.6), (1, 100, 1, 13.91321015404625), (1, 100, 20, 1), (1, 100, 40, 1),
            (2, 50, 5, 5.709949219777522), (1, 1000, 5, 2.7936290965492487), (1, 1, 2, 9.3), (1, 157.9, 20, 0.7746818360646033), (10000, 1, 1, 138254.8576536679), (1, 100, 0, 3.4028234663852886e38),
        ]
        for (mass, stiffness, damping, duration) in measured {
            XCTAssertEqual(LoomCurve.settlingDuration(mass: mass, stiffness: stiffness, damping: damping) / duration, 1, accuracy: 1e-9, "\(mass) \(stiffness) \(damping)")
        }
    }
}
