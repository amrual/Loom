import LoomGeometry
@testable import LoomUI
import XCTest

final class TooltipRegionsTests: XCTestCase {
    func testOnlyRegionsBeforeTheFirstMovedOneStay() {
        let a = CGRect(x: 0, y: 0, width: 10, height: 10), b = a.offsetBy(dx: 0, dy: 10), c = a.offsetBy(dx: 0, dy: 20)
        func unchanged(_ found: [CGRect], _ registered: [CGRect]) -> Int {
            LoomTooltipRegion.unchanged(found.map { LoomTooltipRegion(rect: $0, text: "new") }, since: registered)
        }
        XCTAssertEqual(unchanged([a, b, c], [a, b, c]), 3)
        XCTAssertEqual(unchanged([a, c, b], [a, b, c]), 1)
        XCTAssertEqual(unchanged([a], [a, b]), 1)
        XCTAssertEqual(unchanged([a, b], []), 0)
        XCTAssertEqual(unchanged([], [a]), 0)
    }
}
