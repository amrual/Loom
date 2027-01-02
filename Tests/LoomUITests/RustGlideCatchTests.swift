#if DEBUG && os(macOS)
import AppKit
import LoomCore
@_spi(LoomBench) @testable import LoomUI
import XCTest

final class RustGlideCatchTests: XCTestCase {
    private func withList(_ body: (EventStage, LoomMacPageView, Element) throws -> Void) throws {
        try EventStage.open(.list((0 ..< 900).map { $0 % 40 < 20 ? 30 + $0 % 7 * 5 : 160 + $0 % 11 * 20 })) { stage in
            let scroll = try stage.element(.scroll)
            stage.view.scroll(scroll, toOffset: scroll.maxScrollOffset * 0.6, animated: false)
            stage.show()
            try stage.checkEngine()
            try body(stage, stage.view, scroll)
        }
    }

    func testCatchingAGlideKeepsTheRowsWhereACorrectionPutThem() throws {
        try withList { stage, view, scroll in
            var corrections = 0
            for _ in 0 ..< 60 where corrections < 5 {
                for phase in [128, 1] + Array(repeating: 2, count: 9) + [4] as [Int64] {
                    stage.clock += 1.0 / 120
                    view.scrollWheel(with: try event(phase == 1 || phase == 2 ? 25 : 0, phase: phase, at: stage.clock), at: CGPoint(x: 100, y: 100))
                    _ = view.display.advance(to: stage.opened + stage.clock - EventStage.start)
                }
                stage.clock += 3.0 / 120
                _ = view.display.advance(to: stage.opened + stage.clock - EventStage.start)
                for _ in 0 ..< 40 {
                    stage.clock += EventStage.frame
                    _ = view.display.advance(to: stage.opened + stage.clock - EventStage.start)
                    let model = scroll.scrollOffset.y
                    stage.show()
                    var glide = view.session.handle?.observe([.string("runningGlide")])
                    guard glide?.integer(8) != nil else { break }
                    guard abs(scroll.scrollOffset.y - model) > 2 else { continue }
                    let before = scroll.scrollOffset.y, row = try XCTUnwrap(view.visibleRows().first)
                    view.scrollWheel(with: try event(0, phase: 128, at: stage.clock), at: CGPoint(x: 100, y: 100))
                    stage.show()
                    XCTAssertEqual(scroll.scrollOffset.y, before, accuracy: 0.01)
                    let after = try XCTUnwrap(view.visibleRows().first)
                    XCTAssertEqual(after.index, row.index)
                    XCTAssertEqual(after.rect.minY, row.rect.minY, accuracy: 0.01)
                    corrections += 1
                    break
                }
            }
            XCTAssertGreaterThan(corrections, 0)
        }
    }
}
#endif
