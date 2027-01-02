import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class RenderBugTests: XCTestCase {
    func render(_ source: String, width: CGFloat = 400, height: CGFloat = 600) throws -> (LoomMacPageView, NSWindow) {
        let view = try openPage(source, width: width, height: height, encoded: true)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        return (view, window)
    }

    func index(_ view: LoomMacPageView, _ id: String) throws -> Int {
        let l = try XCTUnwrap(view.attachmentLayers(id: id).first, id)
        return try XCTUnwrap(l.superlayer?.sublayers?.firstIndex { $0 === l }, id)
    }

    func testLayerInsertedByIfStaysBelowLaterSiblings() throws {
        let (view, window) = try render("""
        state on = false
        VStack(spacing: 8, alignment: .leading) {
            Text("toggle").padding(10).background("#dddddd").id("toggle")
            ZStack {
                if on { Rect().fillWidth().fillHeight().cornerRadius(20).background("#e0efff").id("bg") }
                Text("5").id("fg")
            }.frame(width: 52, height: 40)
            ZStack {
                if on { VStack { Rect().frame(width: 20, height: 20).background("#ff0000").id("nested") } }
                Rect().frame(width: 30, height: 30).background("#00ff00").id("cover")
            }.frame(width: 52, height: 40).background("#ffffff")
            Spacer()
        }.padding(10)
        """)
        set(view, "on", .bool(true))
        XCTAssertLessThan(try index(view, "toggle"), try index(view, "bg"))
        XCTAssertLessThan(try index(view, "bg"), try index(view, "fg"))
        XCTAssertLessThan(try index(view, "nested"), try index(view, "cover"))
        set(view, "on", .bool(false))
        set(view, "on", .bool(true))
        XCTAssertLessThan(try index(view, "bg"), try index(view, "fg"))
        XCTAssertLessThan(try index(view, "nested"), try index(view, "cover"))
        _ = window
    }

    func testItemInsertedIntoAZStackForEachKeepsDocumentOrder() throws {
        let (view, window) = try render("""
        state items = ["a", "c"]
        ZStack {
            for x in items { Rect().frame(width: 40, height: 40).background("#ff000040").id(x) }
        }.frame(width: 100, height: 100).background("#ffffff")
        """)
        set(view, "items", .list([.string("a"), .string("b"), .string("c")]))
        XCTAssertLessThan(try index(view, "a"), try index(view, "b"))
        XCTAssertLessThan(try index(view, "b"), try index(view, "c"))
        set(view, "items", .list([.string("z"), .string("a"), .string("b"), .string("c")]))
        XCTAssertLessThan(try index(view, "z"), try index(view, "a"))
        _ = window
    }

    func testPathMorphInsideAMaskKeepsTheContentTiming() throws {
        let (view, window) = try render("""
        state t = 0
        state ps = ["M0 0 L100 50 L200 0", "M0 50 L100 0 L200 50", "M0 20 L100 30 L200 10"]
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 200, height: 50).fill("red").mask { Path(ps[t]).frame(width: 200, height: 50).fill(.text).animation(duration: 0.5, curve: "linear").id("area") }
            Path(ps[t]).frame(width: 200, height: 50).border("#007aff", 1).animation(duration: 0.5, curve: "linear").id("line")
        }.frame(width: 200, height: 50)
        """)
        window.orderFrontRegardless()
        defer { window.orderOut(nil) }
        func shape(_ id: String) throws -> CAShapeLayer {
            try XCTUnwrap((view.attachmentLayer(id: id))?.sublayers?.compactMap { $0 as? CAShapeLayer }.first, id)
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        for (step, wait) in [(1, 0.2), (2, 0.0)] {
            set(view, "t", .int(step))
            let area = try XCTUnwrap(try shape("area").animation(forKey: "path") as? CABasicAnimation)
            let line = try XCTUnwrap(try shape("line").animation(forKey: "path") as? CABasicAnimation)
            XCTAssertEqual(area.duration, line.duration)
            XCTAssertEqual(area.beginTime, line.beginTime)
            XCTAssertEqual(area.timingFunction, line.timingFunction)
            XCTAssertEqual(area.fromValue as! CGPath?, line.fromValue as! CGPath?, "step \(step): the mask starts where the line is")
            XCTAssertEqual(try shape("area").path, try shape("line").path)
            RunLoop.main.run(until: Date().addingTimeInterval(wait))
        }
    }

    func white(in layer: CALayer) -> Int {
        let p = [UInt8]((try? picture(of: layer, layer.bounds)) ?? Data())
        return stride(from: 0, to: p.count, by: 4).filter { i in (0 ..< 4).allSatisfy { p[i + $0] > 230 } }.count
    }
}
