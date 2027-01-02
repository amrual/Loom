import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class MatchedExitTests: XCTestCase {
    private func make(blockTransition: String) throws -> LoomMacPageView {
        let view = try openPage("""
        state big = false
        ZStack(alignment: .topLeading) {
            if big {
                Rect().fill(.blue).frame(width: 80, height: 80).matchedGeometry("m").animation(duration: 0.3).id("new")
            } else {
                ZStack(alignment: .topLeading) {
                    Rect().fill(.red).frame(width: 40, height: 40).matchedGeometry("m").animation(duration: 0.3).id("old")
                }.frame(width: 100, height: 100)\(blockTransition).id("block")
            }
        }
        """, width: 300, height: 300, encoded: true)
        view.structuralAnimation = 0
        view.updateNow()
        return view
    }

    func testMatchedSourcesInsideARetiringBlockAreHiddenWhenTheirCopyTakesOver() throws {
        for transition in [#".transition("fade/0.5|fade/0.5")"#, #".transition(.fade).animation(duration: 0.5)"#] {
            let view = try make(blockTransition: transition)
            let old = try XCTUnwrap(view.element(id: "old")?.renderObject as? LoomLayer)
            view.runtime.set("big", .bool(true))
            view.updateNow()
            XCTAssertNotNil(view.element(id: "new")?.renderObject, transition)
            XCTAssertTrue(old.isHidden, transition)
        }
    }

    private func makeUnstyled() throws -> LoomMacPageView {
        let view = try openPage("""
        state big = false
        ZStack(alignment: .topLeading) {
            if big {
                Rect().fill(.blue).frame(width: 80, height: 80).matchedGeometry("m").id("new")
            } else {
                Rect().fill(.red).frame(width: 40, height: 40).matchedGeometry("m").id("old")
            }
        }
        """, width: 300, height: 300, encoded: true)
        view.structuralAnimation = 0
        view.updateNow()
        return view
    }

    func testAMatchedMoveTakesTheUpdateCurveThenEaseOut() throws {
        let spring = LoomCurve(kind: .spring(mass: 1, stiffness: 555.027, damping: 47.118, springDuration: 0.5), duration: 0.5, delay: 0)
        let springView = try makeUnstyled()
        springView.runtime.animateNextFlush(0.5, curve: spring)
        springView.runtime.set("big", .bool(true))
        springView.updateNow()
        let springLayer = try XCTUnwrap(springView.element(id: "new")?.renderObject as? LoomLayer)
        let springMove = try XCTUnwrap(springLayer.animation(forKey: "loom.matched.position"))
        XCTAssertTrue(springMove is CASpringAnimation)
        XCTAssertEqual(springMove.duration, 0.5, accuracy: 0.001)

        let easedView = try makeUnstyled()
        easedView.runtime.animateNextFlush(0.4)
        easedView.runtime.set("big", .bool(true))
        easedView.updateNow()
        let easedLayer = try XCTUnwrap(easedView.element(id: "new")?.renderObject as? LoomLayer)
        let easedMove = try XCTUnwrap(easedLayer.animation(forKey: "loom.matched.position") as? CABasicAnimation)
        XCTAssertFalse(easedMove is CASpringAnimation)
        XCTAssertEqual(easedMove.duration, 0.4, accuracy: 0.001)
        XCTAssertEqual(easedMove.timingFunction, CAMediaTimingFunction(name: .easeOut))
    }
}
