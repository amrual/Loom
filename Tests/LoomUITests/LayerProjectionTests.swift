import AppKit
import LoomCompiler
import LoomCore
import XCTest
@testable import LoomUI

final class LayerProjectionTests: XCTestCase {
    private func makeView() throws -> LoomMacPageView {
        let view = try openPage("Text(\"Hello\")", width: 100, height: 80)
        view.wantsLayer = true
        view.layoutSubtreeIfNeeded()
        return view
    }

    func testContentMovesIntoTheHostAndBack() throws {
        let view = try makeView()
        let own = try XCTUnwrap(view.layer)
        let host = CALayer()
        view.mountRenderedLayers(in: host)
        XCTAssertTrue(view.content.superlayer === host)
        XCTAssertNil(view.content.animationKeys())
        view.mountRenderedLayers(in: host)
        XCTAssertEqual(host.sublayers?.count, 1)
        view.mountRenderedLayers(in: nil)
        XCTAssertTrue(view.content.superlayer === own)
        XCTAssertNil(host.sublayers)
    }

    func testPointsAndRectsFollowTheHostOffset() throws {
        let view = try makeView()
        let own = try XCTUnwrap(view.layer)
        let host = CALayer()
        host.frame = CGRect(x: 30, y: 20, width: 100, height: 80)
        own.addSublayer(host)
        let rect = CGRect(x: 40, y: 50, width: 10, height: 5)
        XCTAssertEqual(own.convert(rect, to: view.content), rect)
        view.mountRenderedLayers(in: host)
        let projected = own.convert(rect, to: view.content)
        XCTAssertEqual(projected, view.content.convert(rect, from: own))
        XCTAssertNotEqual(projected, rect)
        XCTAssertEqual(view.projectedPoint(fromView: rect.origin), view.content.convert(rect.origin, from: own))
        XCTAssertEqual(view.content.convert(projected, to: own), rect)
    }
}
