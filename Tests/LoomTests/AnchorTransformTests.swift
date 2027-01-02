import Foundation
import LoomGeometry
import XCTest

final class AnchorTransformTests: XCTestCase {
    func testAnchorPoint() {
        let centeredBounds = CGRect(x: 10, y: 20, width: 100, height: 50)
        XCTAssertEqual(LoomTransform3D.anchorPoint(CGPoint(x: 0.5, y: 0.5), in: centeredBounds), CGPoint(x: 60, y: 45))

        let externalBounds = CGRect(x: -20, y: 40, width: 80, height: 40)
        XCTAssertEqual(LoomTransform3D.anchorPoint(CGPoint(x: 1.5, y: -0.25), in: externalBounds), CGPoint(x: 100, y: 30))
    }
}
