import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class MaskOutlineTests: XCTestCase {
    private let data = "M 20 20 L 70 20 L 70 60 L 40 60 L 20 75 Z"

    private func stage(_ arguments: String) throws -> (LoomMacPageView, LoomPathMask) {
        let view = try rendered("state wide = 2.8\nRect().fill(\"#ff0000\").frame(width: 100, height: 90).mask(path: \"\(data)\", \(arguments)).id(\"m\")", width: 100, height: 90, trust: .app)
        return (view, try XCTUnwrap((view.element(id: "m")?.renderObject as? CALayer)?.mask as? LoomPathMask))
    }

    func testTheOutlinesOfEveryWidthAreOneFilledShape() throws {
        let (view, mask) = try stage("outline: [wide, 1.3], join: \"round\", cap: \"round\", fillRule: \"evenOdd\"")
        let source = try XCTUnwrap(LoomPathData.path(data))
        func expected(_ widths: [CGFloat]) -> CGPath {
            let path = CGMutablePath()
            for width in widths { path.addPath(source.copy(strokingWithWidth: width, lineCap: .round, lineJoin: .round, miterLimit: 10)) }
            return path
        }
        XCTAssertEqual(mask.path, expected([2.8, 1.3]))
        XCTAssertEqual(mask.fillRule, .evenOdd)
        XCTAssertNotNil(mask.fillColor)
        XCTAssertNil(mask.strokeColor)
        let shape = try XCTUnwrap(mask.path)
        XCTAssertFalse(shape.contains(CGPoint(x: 45, y: 20), using: .evenOdd), "the middle of the line is open")
        XCTAssertTrue(shape.contains(CGPoint(x: 45, y: 19), using: .evenOdd), "the ring is filled")
        view.runtime.set("wide", 4)
        view.updateNow()
        XCTAssertEqual(mask.path, expected([4, 1.3]))
    }

    func testAMaskWithoutAnOutlineIsUnchanged() throws {
        let (_, mask) = try stage("stroke: 3, outline: nil, cap: \"round\"")
        XCTAssertEqual(mask.path, LoomPathData.path(data))
        XCTAssertEqual(mask.lineWidth, 3)
        XCTAssertNil(mask.fillColor)
    }
}
