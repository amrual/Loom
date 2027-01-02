import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TransitionStagingTests: XCTestCase {
    private func make(_ body: String) throws -> LoomMacPageView {
        let view = try openPage(body, width: 400, height: 200, trust: .app)
        view.structuralAnimation = 0
        view.updateNow()
        return view
    }

    func testAnInsertedViewEntersFromItsOffsetOnItsOwnSpringWhileMovesKeepTheSpring() throws {
        let view = try make("""
        state items = [1, 2]
        HStack(spacing: 10) {
            for it in items key it {
                Rect().frame(width: 40, height: 40).fill(.blue)
                    .transition("springGrow@0.01+x-120|fade/0.2/easeOut")
                    .animation(stiffness: 1000, damping: 500, mass: 3)
                    .id("action_\\(it)")
            }
        }
        """)
        view.runtime.set("items", .list([.int(1), .int(2), .int(3)]))
        view.updateNow()
        let layer = try XCTUnwrap(view.element(id: "action_3")?.renderObject as? LoomLayer)
        let move = try XCTUnwrap(layer.animation(forKey: "appearOffset") as? CASpringAnimation)
        XCTAssertEqual(move.keyPath, "position")
        XCTAssertTrue(move.isAdditive)
        XCTAssertEqual((move.fromValue as? NSValue)?.pointValue, CGPoint(x: -120, y: 0))
        XCTAssertEqual(move.mass, 3)
        XCTAssertEqual(move.stiffness, 1000)
        XCTAssertEqual(move.damping, 500)
        XCTAssertEqual((layer.animation(forKey: "appear") as? CABasicAnimation)?.fromValue as? Double, 0.01)
    }
}
