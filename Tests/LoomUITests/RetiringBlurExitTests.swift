import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class RetiringBlurExitTests: XCTestCase {
    private func make(blockTransition: String, labelTransition: String) throws -> LoomMacPageView {
        let view = try openPage("""
        state big = false
        ZStack(alignment: .topLeading) {
            if big {
                Rect().fill(.blue).frame(width: 80, height: 80).id("new")
            } else {
                ZStack(alignment: .topLeading) {
                    Rect().fill(.red).frame(width: 100, height: 100)
                    Text("Label").font(size: 13).margin(leading: 10, top: 20)\(labelTransition).id("label")
                }.frame(width: 100, height: 100)\(blockTransition).id("block")
            }
        }
        """, width: 300, height: 300, encoded: true)
        view.structuralAnimation = 0
        view.updateNow()
        return view
    }

    func testABlurredExitInsideABlockWithoutAnExitStaysInsideIt() throws {
        let view = try make(blockTransition: ".background(.green)", labelTransition: #".transition("fade/0.5+blur8+lift|fade/0.5+blur8+lift")"#)
        let block = try XCTUnwrap(view.element(id: "block")?.renderObject as? LoomLayer)
        let label = try XCTUnwrap(view.element(id: "label")?.renderObject as? LoomLayer)
        view.runtime.animateNextFlush(0.3)
        view.runtime.set("big", .bool(true))
        view.updateNow()
        XCTAssertNotNil(block.animation(forKey: "retire"))
        XCTAssertTrue(label.superlayer === block)
    }
}
