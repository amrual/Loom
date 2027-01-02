import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ElementRasterTests: XCTestCase {
    func testAnElementRendersAloneAtTheRequestedScaleTopDown() throws {
        let view = try rendered("""
        VStack(spacing: 0) {
            Rect().fill("#FF0000").frame(width: 30, height: 10).id("top")
            Rect().fill("#0000FF").frame(width: 30, height: 10).id("bottom")
        }
        """, width: 30, height: 20, trust: .app)
        CATransaction.flush()
        let image = try XCTUnwrap(view.snapshot(id: "bottom", scale: 2))
        let frame = try XCTUnwrap(view.pageRect(id: "bottom"))
        XCTAssertEqual(frame, CGRect(x: 0, y: 10, width: 30, height: 10))
        XCTAssertEqual(image.width, 60)
        XCTAssertEqual(image.height, 20)
        let whole = try XCTUnwrap(view.snapshotImage(scale: 1))
        let rep = NSBitmapImageRep(cgImage: whole)
        XCTAssertEqual(rep.colorAt(x: 15, y: 2)?.redComponent ?? 0, 1, accuracy: 0.01)
        XCTAssertEqual(rep.colorAt(x: 15, y: 17)?.blueComponent ?? 0, 1, accuracy: 0.01)
        XCTAssertNil(view.snapshot(id: "missing", scale: 2))
        view.setFrameSize(.zero)
        XCTAssertNil(view.snapshotImage(scale: 2))
    }
}
