import LoomCore
import LoomCoreAnimation
@testable import LoomNavigation
import XCTest

final class PortableNavigationTests: XCTestCase {
    func testLensFieldAndSpringPlayback() {
        let layout = LoomGlassLensLayout(frame: .init(x: 4, y: 8, width: 60, height: 20), progress: 0.5,
                                         canvasSize: .init(width: 100, height: 80), scale: 2,
                                         renderOutset: LoomGlassLensFilterConfiguration.renderOutset)
        XCTAssertEqual(layout.fieldBounds.width, 124)
        XCTAssertEqual(layout.cornerRadius, 10)
        let plan = NavigationLayout.spring(duration: 0.25)
        XCTAssertEqual(plan.speed, 2)
        XCTAssertEqual(plan.stiffness, 1000)
        XCTAssertEqual(plan.damping, 500)
        XCTAssertEqual(plan.curve, "linear")
    }
}
