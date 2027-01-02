import Foundation
import XCTest
import LoomCore
@testable import LoomUI

final class TextAtlasPlanTests: XCTestCase {
    private struct Run: LoomClusteredRun {
        let characterRange: NSRange
        let stringIndices: [Int]

        init(_ location: Int, _ indices: [Int]) {
            characterRange = NSRange(location: location, length: indices.count)
            stringIndices = indices
        }
    }

    private let runs = [[Run(0, [0, 1]), Run(2, [2, 3])], [Run(4, [4, 5])]]

    private func plan(range: NSRange? = nil, limit: Int = 100, side: Int = 4096, smooth: Bool = false,
                      ink: CGRect = CGRect(x: 1, y: -2, width: 5, height: 10)) -> LoomTextAtlasPlan<Run>? {
        LoomTextAtlasPlan(lines: [NSRange(location: 0, length: 4), NSRange(location: 4, length: 2)],
                          origins: [CGPoint(x: 0, y: 12), CGPoint(x: 3, y: 32)], text: "abcdef", range: range, at: CGPoint(x: 10, y: 20),
                          scale: 2, smooth: smooth, limit: limit, side: side,
                          runs: { self.runs[$0] }, style: { $0.characterRange.location }, bounds: { _, _ in ink })
    }

    func testARangeKeepsOnlyItsOwnClusters() throws {
        let part = try XCTUnwrap(plan(range: NSRange(location: 3, length: 2)))
        XCTAssertEqual(part.glyphs.map(\.unit), [3, 4])
        XCTAssertEqual(part.glyphs.map(\.line), [0, 1])
        XCTAssertEqual(part.glyphs.map(\.style), [2, 4])
        XCTAssertEqual(part.clusters.map(\.glyphs), [1 ..< 2, 0 ..< 1])
    }

    func testGlyphFramesHoldTheInkFromTheLineBaselineAndTheSheetCellsMatchThem() throws {
        let all = try XCTUnwrap(plan())
        XCTAssertEqual(all.glyphs.count, 6)
        XCTAssertEqual(CGPoint(x: all.glyphs[0].x, y: all.glyphs[0].y), CGPoint(x: 11, y: 24))
        XCTAssertEqual(all.cells[0].frame.tokenRect, CGRect(x: 10, y: 23, width: 7, height: 12))
        XCTAssertEqual(CGPoint(x: all.glyphs[4].x, y: all.glyphs[4].y), CGPoint(x: 14, y: 44))
        XCTAssertEqual(all.cells.count, all.glyphs.count)
        XCTAssertEqual(all.clusters.count, all.cells.count)
        for cell in all.cells {
            XCTAssertEqual(cell.contents.tokenRect.minX * CGFloat(all.width), cell.clip.tokenRect.minX, accuracy: 0.001)
            XCTAssertEqual(cell.contents.tokenRect.maxY * CGFloat(all.height), cell.clip.tokenRect.maxY, accuracy: 0.001)
            XCTAssertEqual(cell.shift_x + cell.frame.x * 2, cell.clip.tokenRect.minX)
            XCTAssertEqual(cell.shift_y + cell.frame.y * 2, cell.clip.tokenRect.minY)
        }
        XCTAssertEqual(try XCTUnwrap(plan(smooth: true)).cells[0].frame.tokenRect, CGRect(x: 9.5, y: 22.5, width: 8, height: 13))
    }

    func testTooManyClustersOrTooLargeASheetFailButNoInkIsEmpty() {
        XCTAssertNotNil(plan(limit: 6))
        XCTAssertNil(plan(limit: 5))
        XCTAssertNil(plan(side: 20))
        XCTAssertEqual(plan(ink: .null)?.clusters.count, 0)
        XCTAssertEqual(plan(ink: CGRect(x: 0, y: 0, width: 0, height: 4))?.clusters.count, 0)
    }
}
