import Foundation
import LoomCore
import LoomGeometry
@testable import LoomUI
import XCTest

final class EffectGeometryTests: XCTestCase {
    func testFitCentersAndScalesAspectRatioAndHandlesDegenerateBoxes() {
        let fitted = LoomEffectGeometry.fit(CGRect(x: 10, y: 20, width: 40, height: 20), in: CGRect(x: 0, y: 0, width: 80, height: 80))
        XCTAssertEqual(fitted.a, 2, accuracy: 1e-6)
        XCTAssertEqual(fitted.d, 2, accuracy: 1e-6)
        XCTAssertEqual(fitted.tx, -20, accuracy: 1e-6)
        XCTAssertEqual(fitted.ty, -20, accuracy: 1e-6)

        let horizontalLine = LoomEffectGeometry.fit(CGRect(x: 5, y: 10, width: 20, height: 0), in: CGRect(x: 0, y: 0, width: 40, height: 20))
        XCTAssertEqual(horizontalLine.a, 2, accuracy: 1e-6)
        XCTAssertEqual(horizontalLine.d, 2, accuracy: 1e-6)
        XCTAssertEqual(horizontalLine.tx, -10, accuracy: 1e-6)
        XCTAssertEqual(horizontalLine.ty, -10, accuracy: 1e-6)

        XCTAssertEqual(LoomEffectGeometry.fit(.zero, in: CGRect(x: 0, y: 0, width: 40, height: 40)), .identity)
        XCTAssertEqual(LoomEffectGeometry.fit(CGRect(x: 0, y: 0, width: 10, height: 10), in: .zero), .identity)
        XCTAssertEqual(
            LoomEffectGeometry.pathTransform(boundingBox: CGRect(x: 0, y: 0, width: 10, height: 10), in: CGRect(x: 0, y: 0, width: 50, height: 50), contentMode: "original"),
            .identity
        )
        XCTAssertNotEqual(
            LoomEffectGeometry.pathTransform(boundingBox: CGRect(x: 0, y: 0, width: 10, height: 10), in: CGRect(x: 0, y: 0, width: 50, height: 50), contentMode: "fit"),
            .identity
        )
    }
}
