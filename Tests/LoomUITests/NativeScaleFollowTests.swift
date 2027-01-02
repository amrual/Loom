import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class NativeScaleFollowTests: LoomUITestCase {
    private func makeView(_ source: String) throws -> LoomMacPageView {
        let view = try openPage(source, width: 300, height: 400, encoded: true)
        view.structuralAnimation = 0
        view.media = { _, _ in EmptyControl(followsMotion: true) }
        keepWindow(view, frame: NSRect(x: 0, y: 0, width: 300, height: 400))
        view.updateNow()
        CATransaction.flush()
        return view
    }

    private static let direct = """
    state pinch = 1
    ZStack(alignment: .topLeading) {
        Rect().fill("#3366cc").frame(width: 100, height: 50).id("d1")
        Media("row:1").frame(width: 100, height: 50).id("m1")
    }.fillWidth().fillHeight().scale(pinch).id("page")
    """

    private func frame(of layer: CALayer, in view: LoomMacPageView) throws -> CGRect {
        layer.convert(layer.bounds, to: try XCTUnwrap(view.layer))
    }

    func testScaleLandsOnADirectNative() throws {
        let view = try makeView(Self.direct)
        let native = try XCTUnwrap(natives(view).first)
        XCTAssertTrue(CATransform3DIsIdentity(try XCTUnwrap(native.layer).transform))
        for pinch in [1.04, 0.96] {
            view.runtime.set("pinch", .double(pinch))
            view.updateNow()
            let drawn = try XCTUnwrap(view.attachmentLayer(id: "d1"))
            let drawnFrame = try frame(of: drawn, in: view)
            let nativeFrame = try frame(of: try XCTUnwrap(native.layer), in: view)
            XCTAssertEqual(try XCTUnwrap(native.layer).transform.m11, CGFloat(pinch), accuracy: 0.0001)
            XCTAssertEqual(nativeFrame.minX, drawnFrame.minX, accuracy: 0.01)
            XCTAssertEqual(nativeFrame.minY, drawnFrame.minY, accuracy: 0.01)
            XCTAssertEqual(nativeFrame.width, drawnFrame.width, accuracy: 0.01)
        }
        view.runtime.set("pinch", .double(1))
        view.updateNow()
        XCTAssertTrue(CATransform3DIsIdentity(try XCTUnwrap(native.layer).transform))
    }
}
