import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class SharedTransitionRuleTests: LoomUITestCase {
    private func view(_ source: String, structural: Double = 0) throws -> LoomMacPageView {
        let view = try openPage(source, width: 200, height: 100)
        view.structuralAnimation = structural
        shown(view)
        CATransaction.flush()
        return view
    }

    private func show(_ view: LoomMacPageView, _ shown: Bool) {
        view.runtime.set("shown", .bool(shown))
        view.updateNow()
    }

    private func layer(_ view: LoomMacPageView, _ id: String = "box") throws -> LoomLayer {
        try XCTUnwrap(view.element(id: id)?.renderObject as? LoomLayer)
    }

    func testARemovedViewPlaysTheExitOfTheLayerThatLeaves() throws {
        let cases: [(outer: String, inner: String, leaves: Double?)] = [
            ("", "fade|fade/0.6", 0.6), ("", "none", nil), ("", "fade", 0.3), ("fade|fade/0.4", "fade|fade/0.6", 0.4), ("fade", "fade|fade/0.6", 0.3), ("none", "fade|fade/0.6", 0.6), ("none", "", nil)
        ]
        for (outer, inner, leaves) in cases {
            let view = try view("""
            state shown = true
            ZStack(alignment: .topLeading) {
                Rect().frame(width: 50, height: 50).fill(.red)
                if shown { HStack { Rect().frame(width: 40, height: 30).fill(.blue).transition("\(inner)").id("box") }.transition("\(outer)").id("row") }
            }
            """, structural: 0.3)
            let box = try layer(view), top = view.element(id: "row")?.renderObject as? LoomLayer ?? box, name = "\(outer) \(inner)"
            show(view, false)
            XCTAssertEqual(top.superlayer != nil, leaves != nil, name)
            XCTAssertEqual(top.animation(forKey: "retire")?.duration, leaves, name)
            XCTAssertTrue(top === box || box.animation(forKey: "retire") == nil, name)
        }
    }
}
