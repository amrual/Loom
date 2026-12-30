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
}
