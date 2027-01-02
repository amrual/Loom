import LoomCore
@testable import LoomUI
import XCTest

final class GlassInteractionPolicyTests: XCTestCase {
    func testLiftSprings() {
        let on = LoomGlassPressSpringParameters.liftOn
        XCTAssertEqual(on.mass, 1.36)
        XCTAssertEqual(on.stiffness, 568)
        XCTAssertEqual(on.damping, 39.7)
        let off = LoomGlassPressSpringParameters.liftOff
        XCTAssertEqual(off.mass, 2)
        XCTAssertEqual(off.stiffness, 460)
        XCTAssertEqual(off.damping, 21.8)
    }

    func testOnlyAChangedTransformWithASpringAnimates() {
        XCTAssertTrue(LoomGlassTouchPolicy.shouldAnimatePress(hasSpring: true, transformsEqual: false))
        XCTAssertFalse(LoomGlassTouchPolicy.shouldAnimatePress(hasSpring: false, transformsEqual: false))
        XCTAssertFalse(LoomGlassTouchPolicy.shouldAnimatePress(hasSpring: true, transformsEqual: true))
    }
}
