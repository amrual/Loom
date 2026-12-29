import LoomCore
@testable import LoomUI
import XCTest

final class TokenFlowTests: XCTestCase {
    func testMeasuringTheHeightStopsAtTheLimitWithoutChangingTheResult() {
        var random = SystemRandomNumberGenerator()
        for _ in 0..<2000 {
            let width = CGFloat.random(in: 60...700, using: &random)
            let widths = (0..<Int.random(in: 0...30, using: &random)).map { _ in CGFloat.random(in: 34...240, using: &random) }
            var measured = 0
            let lazy = widths.lazy.map { width -> CGFloat in
                measured += 1
                return width
            }
            let short = LoomTokenFlow.layout(widths: lazy, width: width, heightOnly: true)
            XCTAssertTrue(short.origins.isEmpty)
            XCTAssertEqual(min(short.contentHeight, 108), min(LoomTokenFlow.layout(widths: widths, width: width).contentHeight, 108))
            XCTAssertLessThanOrEqual(measured, widths.count)
        }
        var measured = 0
        let many = (0..<100).lazy.map { _ -> CGFloat in
            measured += 1
            return 300
        }
        _ = LoomTokenFlow.layout(widths: many, width: 320, heightOnly: true)
        XCTAssertEqual(measured, 4)
    }

    func testTheEditorIsClippedOnlyWhileItIsPartlyScrolledOut() {
        let size = CGSize(width: 200, height: 108)
        XCTAssertNil(LoomTokenFlow.clip(of: CGRect(x: 5, y: 90, width: 190, height: 16), in: size))
        XCTAssertNil(LoomTokenFlow.clip(of: CGRect(x: 5, y: 300, width: 0, height: 16), in: size))
        XCTAssertEqual(LoomTokenFlow.clip(of: CGRect(x: 5, y: 100, width: 190, height: 16), in: size), CGRect(x: 0, y: 0, width: 190, height: 8))
        XCTAssertEqual(LoomTokenFlow.clip(of: CGRect(x: 5, y: -6, width: 190, height: 16), in: size), CGRect(x: 0, y: 6, width: 190, height: 10))
        XCTAssertEqual(LoomTokenFlow.clip(of: CGRect(x: 5, y: 200, width: 190, height: 16), in: size)?.isNull, true)
    }
}
