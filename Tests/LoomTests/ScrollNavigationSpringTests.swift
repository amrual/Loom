import LoomCore
import XCTest

final class ScrollNavigationSpringTests: XCTestCase {
    func testARevealIsASpringNearbyAndCurvesPastItsRowFromFarAway() {
        let near = LoomRevealMotion.curve(near: true), far = LoomRevealMotion.curve(near: false)
        XCTAssertEqual([near.duration, far.duration], [0.35, 0.35])
        for (elapsed, spring, bend) in [(0, 0, 0), (0.035, 0.23223, 0.21048), (0.07, 0.54478, 0.39107), (0.175, 0.94203, 0.78112), (0.315, 0.99751, 1.00154), (0.35, 1, 1)] {
            XCTAssertEqual(near.progress(at: elapsed), spring, accuracy: 0.0001, "near after \(elapsed) s")
            XCTAssertEqual(far.progress(at: elapsed), bend, accuracy: 0.0001, "far after \(elapsed) s")
        }
    }
}
