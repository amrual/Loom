import CLoomBridge
import XCTest
import LoomCore
import LoomGeometry
@testable import LoomUI

final class TextPathLayoutTests: XCTestCase {
    func testClusterLayoutsRankingTrackingCopiesAndFiltering() throws {
        let pens: [LoomTextPathLayout.PenKey: LoomTextPathLayout.Pen] = [
            .init(line: 1, location: 0): .init(x: 0, advance: 10, lineStart: 40),
            .init(line: 0, location: 1): .init(x: 12, advance: 8, lineStart: 0),
            .init(line: 0, location: 0): .init(x: 0, advance: 10, lineStart: 0)
        ]
        let glyphs: [LoomVectorGlyph] = [
            .init(line: 0, location: 1, frame: .init(x: 20, y: 10, width: 8, height: 10), origin: (2, 3)),
            .init(line: 0, location: 0, frame: .init(x: 0, y: 10, width: 0, height: 10), origin: (2, 3)),
            .init(line: 0, location: 9, frame: .init(x: 5, y: 10, width: 6, height: 10), origin: (2, 3)),
            .init(line: 1, location: 0, frame: .init(x: 10, y: 30, width: 10, height: 20), origin: (4, 20))
        ]
        let bounds = CGRect(x: 0, y: 0, width: 100, height: 100)
        var state = LoomTextPathLayout.State()
        var spec = try XCTUnwrap(LoomTextPathSpec(.record(["repeat": .int(2), "tracking": .int(4), "anchor": .string("center")])))
        var box = LoomVectorTextBox(lines: 2, height: 40, origin: (10, 5), is_centered: true)
        let plan = try XCTUnwrap(state.place(spec: spec, bounds: bounds, animate: false, carried: 0, now: 0, box: box, pens: pens, glyphs: glyphs))
        let centered = plan.layouts
        XCTAssertEqual(centered.count, 2)
        XCTAssertEqual(centered[0].glyph, 0)
        XCTAssertEqual(CGPoint(x: centered[0].center.0, y: centered[0].center.1), CGPoint(x: 28, y: 15))
        XCTAssertEqual(CGPoint(x: centered[0].anchor.0, y: centered[0].anchor.1), CGPoint(x: 1.0, y: 0.5))
        XCTAssertEqual(centered[0].distance, 22)
        XCTAssertEqual(centered[1].glyph, 3)
        XCTAssertEqual(CGPoint(x: centered[1].center.0, y: centered[1].center.1), CGPoint(x: 19, y: 35))
        XCTAssertEqual(centered[1].distance, 55)
        XCTAssertEqual(plan.placements.map(\.point), [CGPoint(x: 22, y: 0), CGPoint(x: 55, y: 0), CGPoint(x: 78, y: 100), CGPoint(x: 45, y: 100)])

        spec.centered = false
        spec.copies = 1
        spec.tracking = 0
        box.is_centered = false
        let baseline = try XCTUnwrap(state.place(spec: spec, bounds: bounds, animate: false, carried: 0, now: 0, box: box, pens: pens, glyphs: glyphs))
        XCTAssertEqual(baseline.layouts.map { $0.center.1 }, [8, 25])
        spec.copies = 0
        XCTAssertNil(state.place(spec: spec, bounds: bounds, animate: false, carried: 0, now: 0, box: .init(), pens: pens, glyphs: glyphs))
    }

    func testStatePlaceStaticMovingIdempotencyAndTravelled() {
        let bounds = CGRect(x: 0, y: 0, width: 100, height: 100)
        let clusters: [LoomVectorCluster] = [
            .init(distance: 10, copy: 0),
            .init(distance: 10, copy: 1)
        ]
        var state = LoomTextPathLayout.State()

        let staticSpec = LoomTextPathSpec(.record(["offset": .double(5), "radius": .double(10), "speed": .double(0), "repeat": .int(2)]))!
        var clockRead = false
        let staticPlan = state.place(spec: staticSpec, bounds: bounds, animate: true, carried: 50, now: { clockRead = true; return 10 }(), clusters: clusters)
        XCTAssertNotNil(staticPlan)
        XCTAssertFalse(clockRead)
        XCTAssertEqual(staticPlan?.carried, 0)
        XCTAssertNil(staticPlan?.animation)
        XCTAssertEqual(staticPlan?.placements.count, 2)
        XCTAssertNil(state.travelled(spec: staticSpec, now: 12))

        XCTAssertNil(state.place(spec: staticSpec, bounds: bounds, animate: true, carried: 0, now: { clockRead = true; return 20 }(), clusters: clusters))
        XCTAssertFalse(clockRead)

        let movingSpec = LoomTextPathSpec(.record(["offset": .double(-20), "radius": .double(0), "speed": .double(40), "repeat": .int(2)]))!
        let movingPlan = state.place(spec: movingSpec, bounds: bounds, animate: true, carried: 412, now: 100, clusters: clusters)
        XCTAssertNotNil(movingPlan)
        XCTAssertEqual(movingPlan?.carried ?? -1, 12, accuracy: 0.0001)
        XCTAssertNotNil(movingPlan?.animation)
        XCTAssertEqual(movingPlan?.animation?.steps, 200)
        XCTAssertEqual(movingPlan?.animation?.points.count, 201)
        XCTAssertEqual(movingPlan?.animation?.angles.count, 201)
        XCTAssertEqual(movingPlan?.animation?.keyTimes.first, 0)
        XCTAssertEqual(movingPlan?.animation?.keyTimes.last, 1)
        XCTAssertEqual(movingPlan?.animation?.timeOffsets.count, 2)
        XCTAssertEqual(movingPlan?.animation?.duration ?? 0, 10, accuracy: 0.0001)
        XCTAssertEqual(movingPlan?.animation?.timeOffsets[0] ?? 0, Double(2 / 40.0), accuracy: 0.0001)
        XCTAssertEqual(movingPlan?.animation?.timeOffsets[1] ?? 0, Double(202 / 40.0), accuracy: 0.0001)

        XCTAssertEqual(state.travelled(spec: movingSpec, now: 102.5) ?? 0, 112, accuracy: 0.0001)
        XCTAssertNil(state.travelled(spec: staticSpec, now: 102.5))

        let pausedSpec = LoomTextPathSpec(.record(["offset": .double(0), "radius": .double(0), "speed": .double(40), "repeat": .int(1)]))!
        let pausedPlan = state.place(spec: pausedSpec, bounds: bounds, animate: false, carried: 80, now: { clockRead = true; return 200 }(), clusters: [.init(distance: 0, copy: 0)])
        XCTAssertFalse(clockRead)
        XCTAssertEqual(pausedPlan?.carried, 0)
        XCTAssertNil(pausedPlan?.animation)
        XCTAssertNil(state.travelled(spec: pausedSpec, now: 205))
    }
}
