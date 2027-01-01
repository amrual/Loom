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

    func testPressRoutingAndRelease() {
        func action(layer: Bool = true, tracking: Bool = true) -> LoomGlassTouchAction {
            LoomGlassTouchPolicy.decide(start: .zero, point: .zero, tracking: tracking, animated: true,
                                        hasLayer: layer, isInteractive: true,
                                        layerSize: CGSize(width: 80, height: 80))
        }
        XCTAssertEqual(action(layer: false, tracking: false), .missingLayer(release: true))
        XCTAssertEqual(action(), .apply(.init(scaleX: 1.05, scaleY: 1.05, tx: 0, ty: 0), .liftOn))
        XCTAssertEqual(action(tracking: false), .apply(nil, .liftOff))
        XCTAssertTrue(LoomGlassTouchPolicy.shouldSkipFollowPress(hasSpring: false, transformsEqual: true))
        XCTAssertFalse(LoomGlassTouchPolicy.shouldAnimatePress(hasSpring: true, transformsEqual: true))
    }
}
