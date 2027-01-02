import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class KeyedExitMoveTests: XCTestCase {
    private func view(_ source: String, structural: Double = 0) throws -> LoomMacPageView {
        let view = try openPage(source, width: 300, height: 100)
        view.structuralAnimation = structural
        view.updateNow()
        return view
    }

    func testClusterShapedSegmentsMoveAndShrinkTheirIcon() throws {
        let view = try view("""
        state width = 128
        state items = ["a", "b", "c"]
        func segment() = width / max(1, count(items))
        HStack(spacing: 0) {
            for b, i in items key b {
                HStack(spacing: 0) {
                    ZStack {
                        for k in [b] key k { Rect().frame(width: 20, height: 20).fill(.accent).transition("grow|shrink").id("icon" + k) }
                    }.frame(width: 40, height: 40).offset(x: 4 + i * 40 - floor(i * segment())).transition("|shrink").animation(duration: 0.2, curve: "easeInOut").id("z" + b)
                    Spacer()
                }.frame(width: floor((i + 1) * segment()) - floor(i * segment()), height: 40).id(b).accessibility(b, role: "button").onTap { width = width }
            }
        }
        """)
        let za = try layer(view, "za")
        let zb = try layer(view, "zb")
        let start = zb.convert(CGPoint(x: zb.bounds.midX, y: zb.bounds.midY), to: view.layer)
        view.runtime.set("items", .list([.string("b"), .string("c")]))
        view.runtime.set("width", .double(88))
        view.updateNow()
        XCTAssertNotNil(za.animation(forKey: "retireScale"), "the leaving icon shrinks")
        XCTAssertNotNil(za.superlayer)
        let end = zb.convert(CGPoint(x: zb.bounds.midX, y: zb.bounds.midY), to: view.layer)
        XCTAssertNotEqual(start, end)
        var animated = false
        var l: CALayer? = zb
        while let x = l, x !== view.layer {
            if x.animation(forKey: "position") != nil { animated = true }
            l = x.superlayer
        }
        XCTAssertTrue(animated, "a remaining icon moves to its new place")
        view.runtime.set("items", .list([.string("b"), .string("c"), .string("d")]))
        view.updateNow()
        XCTAssertNil(try layer(view, "zd").animation(forKey: "appear"), "a new segment grows only through its icon")
        XCTAssertNotNil(try layer(view, "icond").animation(forKey: "appear"))
    }
}
