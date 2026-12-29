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

    func testATokenPopsFromItsMiddle() {
        let popped = LoomTokenMotion.popped(CGSize(width: 80, height: 22))
        assertEqual(apply(popped, CGPoint(x: 40, y: 11)), CGPoint(x: 40, y: 11))
        assertEqual(apply(popped, .zero), CGPoint(x: 16, y: 4.4))
        XCTAssertEqual(LoomTokenMotion.ease.duration, 0.2)
        XCTAssertEqual(LoomTokenMotion.shrink.progress(at: 0.1), 1 - LoomTokenMotion.ease.progress(at: 0.1), accuracy: 1e-6)
    }

    func testADigitIsCenteredInItsCellAndRisesIntoPlace() {
        let motion = LoomCodeDigitMotion(size: CGSize(width: 15, height: 31), scale: 2)
        XCTAssertEqual(motion.frame, CGRect(x: 13, y: 7, width: 15, height: 31))
        XCTAssertEqual(motion.start, CGPoint(x: 13, y: 12))
    }

    func testADigitGrowsAroundAWholePixelOfItsScreen() {
        let size = CGSize(width: 15, height: 31)
        for (scale, pivot) in [(1, CGPoint(x: 7, y: 15)), (2, CGPoint(x: 7.5, y: 15.5))] as [(CGFloat, CGPoint)] {
            let motion = LoomCodeDigitMotion(size: size, scale: scale)
            for transform in [motion.small, motion.full, motion.gone] { assertEqual(apply(transform, pivot), pivot) }
            XCTAssertEqual(motion.small.m11, 0.1)
            XCTAssertEqual(motion.gone.m22, 0.01)
            XCTAssertTrue(motion.full.isIdentity)
        }
    }

    func testTheDigitSpringSettlesWithTheFade() {
        XCTAssertEqual(LoomCodeDigitMotion.springSpeed(settling: 1), 5)
        XCTAssertEqual(LoomCodeDigitMotion.springSpeed(settling: 0.2), 1)
        XCTAssertEqual(LoomCodeDigitMotion.ease.duration, LoomCodeDigitMotion.spring.duration)
    }
}
