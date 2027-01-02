import XCTest
import AppKit
@testable import Loom2D
import LoomCompiler
import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class PluginTests: Loom2DTestCase {
    func view(_ source: String, size: CGSize = CGSize(width: 400, height: 600)) throws -> LoomMacPageView {
        let doc = try LoomCompiler.compile(source)
        let v = LoomMacPageView.chrome(doc, context: .init(theme: .light, localize: { $0 }), frame: NSRect(origin: .zero, size: size))
        v.updateNow()
        return v
    }

    func testRustPageOwnsBodiesAndBurst() throws {
        let v = try view("""
        import p2d
        Physics {
            Rect().frame(width: 20, height: 20).body(.dynamic).id("ball")
            Button("Go") { p2d.burst(100, 100, 20) }.id("go")
        }.frame(width: 200, height: 200).id("stage")
        """)
        XCTAssertTrue(v.automationTap("go"))
        var confetti = try XCTUnwrap(v.runtime.handle?.observe([.string("confetti"), .string("stage")]))
        XCTAssertEqual(confetti.count(), 20)
        XCTAssertFalse(Mirror(reflecting: v).children.contains { $0.label == "bodies" })
    }

    func testPageAppliesAnImpulseOnceWithAFixedTickHandler() throws {
        let v = try view("""
        import p2d
        state ticks = 0
        on fixedTick(dt) { ticks += 1 }
        on launch() { p2d.push("ball", 100, 0) }
        state ball = nil
        on inspect() { ball = p2d.body("ball") }
        Physics(gravity: [0, 0]) {
            Rect().frame(width: 20, height: 20).body(.dynamic, drag: true).id("ball")
        }.frame(width: 200, height: 200)
        """)
        XCTAssertTrue(v.handle("launch"))
        v.updateNow()
        XCTAssertTrue(v.handle("inspect"))
        guard case let .record(body)? = v.runtime.value(of: "ball") else { return XCTFail("missing ball") }
        XCTAssertEqual(try XCTUnwrap(body["vx"]?.asDouble), 100, accuracy: 0.01)
        let before = try v.drawn("ball")
        let start = Date().timeIntervalSince1970
        for i in 1...6 { _ = v.display.advance(to: start + Double(i) / 60) }
        XCTAssertGreaterThan(try v.drawn("ball").minX, before.minX + 5)
        XCTAssertGreaterThan(v.runtime.value(of: "ticks")?.asInt ?? 0, 0)
        XCTAssertFalse(Mirror(reflecting: v).children.contains { $0.label == "bodies" })
    }


    func testRenderedFrameFollowsBodiesAndTheirDescendants() throws {
        let v = try view("""
        Physics(gravity: [0, 1500]) {
            VStack(spacing: 0) { Text("label").frame(width: 60, height: 20).id("label") }.frame(width: 80, height: 40).offset(x: 40, y: 20).body(.dynamic).id("box")
            Rect().frame(width: 400, height: 20).offset(x: 0, y: 500).body(.static).id("floor")
        }.frame(width: 400, height: 600)
        """)
        let start = Date().timeIntervalSince1970
        for i in 1...120 { _ = v.display.advance(to: start + Double(i) / 60) }
        let rendered = try v.drawn("box")
        XCTAssertEqual(rendered.maxY, 500, accuracy: 2, "the box rests on the floor")
        XCTAssertEqual(rendered.width, 80, accuracy: 0.5)
        XCTAssertLessThan(try v.unposed("box").maxY, 100, "the layout frame stays where the body started")
        let l = try v.drawn("label")
        XCTAssertEqual(l.minY - rendered.minY, try v.unposed("label").minY - v.unposed("box").minY, accuracy: 0.5)
    }
}
