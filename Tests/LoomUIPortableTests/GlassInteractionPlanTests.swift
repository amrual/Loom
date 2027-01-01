import Foundation
import LoomCore
@testable import LoomUI
import XCTest

final class GlassInteractionPlanTests: XCTestCase {
    func testPressOffsetAndScaledSpringMath() {
        XCTAssertEqual(GlassInteractionPlan.pressOffset(origin: CGPoint(x: 10, y: 20), moved: CGPoint(x: 17, y: 14)), CGPoint(x: 7, y: -6))

        let scaled = GlassInteractionPlan.scaledPressSpring(mass: 5, stiffness: 900, damping: 88, settlingDuration: 0.6, targetDuration: 0.3)
        XCTAssertEqual(scaled.mass, 5)
        XCTAssertEqual(scaled.stiffness, 3600, accuracy: 0.0001)
        XCTAssertEqual(scaled.damping, 176, accuracy: 0.0001)
    }

    func testFollowingPressUsesRelativePosition() {
        let start = CGPoint(x: 2, y: 3)
        let point = CGPoint(x: 6, y: 5)
        let delta = LoomGlassTouchPlan.delta(from: start, to: point, tracking: true)
        XCTAssertEqual(LoomGlassPressGeometry.translation(position: point, center: start, offset: delta, scaleX: 2, scaleY: 0.5),
                       CGPoint(x: 8, y: 1))
        XCTAssertEqual(LoomGlassTouchPlan.delta(from: start, to: point, tracking: false), .zero)
    }
}
