import XCTest
@testable import LoomCore
import LoomGeometry
@testable import LoomUI

final class RowMotionRuntimePlanTests: XCTestCase {
    func testKeysAndGuards() {
        XCTAssertEqual(LoomRowMotionRuntimePlan.positionKey, "tableRowResize.position")
        XCTAssertEqual(LoomRowMotionRuntimePlan.verticalDirection(isFlipped: true), 1)
        XCTAssertEqual(LoomRowMotionRuntimePlan.verticalDirection(isFlipped: false), -1)
        XCTAssertTrue(LoomRowMotionRuntimePlan.shouldCaptureDrawnLayer(isLayerless: true, isFirst: true))
        XCTAssertFalse(LoomRowMotionRuntimePlan.shouldCaptureDrawnLayer(isLayerless: false, isFirst: true))
        XCTAssertTrue(LoomRowMotionRuntimePlan.shouldCaptureDrawnLayer(isLayerless: false, isFirst: false))
        XCTAssertEqual(LoomRowMotionRuntimePlan.liftedAncestorLimit, 6)
        let chain = (0..<8).map { Element(node: Int32($0), kind: .vstack) }
        for index in 1..<chain.count { chain[index].parent = chain[index - 1] }
        let leaf = chain[7]
        XCTAssertTrue(LoomRowMotionRuntimePlan.isRowLifted(leaf) { $0 === chain[7] })
        XCTAssertTrue(LoomRowMotionRuntimePlan.isRowLifted(leaf) { $0 === chain[2] })
        XCTAssertFalse(LoomRowMotionRuntimePlan.isRowLifted(leaf) { $0 === chain[1] })
    }
}
