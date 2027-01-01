@testable import LoomUI
import XCTest

final class LensPlanTests: XCTestCase {
    private let lens = CGRect(x: 10, y: 20, width: 40, height: 30)
    private let moved = CGRect(x: 60, y: 20, width: 40, height: 30)

    private func plan(_ frame: CGRect? = nil, progress: CGFloat = 0, scale: CGFloat = 2,
                      canvas: CGSize = CGSize(width: 200, height: 40)) -> LoomLensPlan {
        LoomLensPlan(frame: frame ?? lens, progress: progress, scale: scale, canvas: canvas)
    }

    func testOnlyARealChangeAdvances() throws {
        var stage = LoomLensStage()
        XCTAssertTrue(stage.advance(to: plan()))
        XCTAssertFalse(stage.advance(to: plan()))
        for next in [plan(progress: 1), plan(moved), plan(scale: 1), plan(canvas: CGSize(width: 80, height: 40))] {
            XCTAssertTrue(stage.advance(to: next))
            XCTAssertEqual(stage.state, next)
        }
        stage.reset()
        XCTAssertNil(stage.state)
        XCTAssertTrue(stage.advance(to: plan()))
    }

    func testAThumbNodeCarriesItsPlan() throws {
        let bounds = CGRect(x: -32, y: -32, width: 144, height: 114)
        func node(_ flags: UInt32) -> LoomLensPlan? {
            LoomLensPlan(flags: flags, frame: lens, progress: 0.5, scale: 2, renderBounds: bounds)
        }
        XCTAssertNil(node(0))
        let shown = try XCTUnwrap(node(1))
        XCTAssertFalse(shown.showsSurface)
        XCTAssertFalse(shown.closes)
        XCTAssertEqual(shown.renderBounds, bounds)
        XCTAssertTrue(try XCTUnwrap(node(3)).showsSurface)
        XCTAssertTrue(try XCTUnwrap(node(5)).closes)
    }
}
