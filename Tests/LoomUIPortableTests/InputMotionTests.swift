import Foundation
import LoomCore
import LoomGeometry
@testable import LoomUI
import XCTest

final class InputMotionTests: XCTestCase {
    private func apply(_ t: LoomTransform3D, _ point: CGPoint) -> CGPoint {
        CGPoint(x: point.x * t.m11 + point.y * t.m21 + t.m41, y: point.x * t.m12 + point.y * t.m22 + t.m42)
    }

    private func assertEqual(_ a: CGPoint, _ b: CGPoint, line: UInt = #line) {
        XCTAssertEqual(a.x, b.x, accuracy: 1e-9, line: line)
        XCTAssertEqual(a.y, b.y, accuracy: 1e-9, line: line)
    }

    func testAScaleKeepsItsPivotInPlace() {
        let t = LoomTransform3D.scale(0.5, about: CGPoint(x: 20, y: 10))
        assertEqual(apply(t, CGPoint(x: 20, y: 10)), CGPoint(x: 20, y: 10))
        assertEqual(apply(t, .zero), CGPoint(x: 10, y: 5))
        assertEqual(apply(t, CGPoint(x: 40, y: 20)), CGPoint(x: 30, y: 15))
    }

    func testADigitIsCenteredInItsCellAndRisesIntoPlace() {
        XCTAssertEqual(LoomCodeDigitMotion(size: CGSize(width: 15, height: 31)).frame, CGRect(x: 13, y: 7, width: 15, height: 31))
        XCTAssertEqual(LoomCodeDigitMotion.entering(at: 0).rise, 5)
    }
}
