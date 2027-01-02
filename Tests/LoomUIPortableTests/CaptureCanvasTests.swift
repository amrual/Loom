import LoomGeometry
@testable import LoomUI
import XCTest

final class CaptureCanvasTests: XCTestCase {
    func testACanvasCoversPartialPixels() {
        let canvas = LoomCaptureCanvas(covering: CGSize(width: 10.25, height: 20), scale: 2)
        XCTAssertEqual(canvas, LoomCaptureCanvas(width: 21, height: 40, scale: 2))
        XCTAssertEqual(canvas.frame, CGRect(x: 0, y: 0, width: 21, height: 40))
        XCTAssertEqual(canvas.holder, CGRect(x: 0, y: 0, width: 10.5, height: 20))
    }

    func testTheTopOfALayerLandsOnTheTopRow() {
        let canvas = LoomCaptureCanvas(width: 20, height: 40, scale: 2)
        XCTAssertEqual(CGPoint(x: 0, y: 0).applying(canvas.transform), CGPoint(x: 0, y: 40))
        XCTAssertEqual(CGPoint(x: 10, y: 20).applying(canvas.transform), CGPoint(x: 20, y: 0))
    }

    func testAScrolledLayerIsDrawnFromItsVisibleCorner() {
        let bounds = CGRect(x: -3, y: 100, width: 10, height: 20)
        let transform = LoomCaptureCanvas(covering: bounds.size, scale: 2).transform(for: bounds)
        XCTAssertEqual(CGPoint(x: -3, y: 100).applying(transform), CGPoint(x: 0, y: 40))
        XCTAssertEqual(CGPoint(x: 7, y: 120).applying(transform), CGPoint(x: 20, y: 0))
    }
}
