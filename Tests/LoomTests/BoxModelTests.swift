import XCTest
@testable import LoomCore
@testable import LoomCompiler

final class BoxModelTests: XCTestCase {
    private func find(_ root: Element, _ id: String) -> Element { (root.style.id == id ? root : root.descendant(id: id))! }

    func testModifiersOfAGroupFollowTheState() throws {
        let rt = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
        state open = false
        state log = []
        component Details() { Group { Text("One"); Text("Two") } }
        VStack {
            Group { Text("Direct").id("text") }.hidden(!open).color(open ? "#FF0000" : "#0000FF").id("direct").onChange(of: open) { log.append(newValue) }
            Details().hidden(!open).id("component")
            for row in [1, 2] key row { Group { Text("Row") }.hidden(open == (row == 1)).id("row-\\(row)") }
        }
        """), trust: .untrusted))
        _ = rt.flush()
        for open in [false, true, false] {
            rt.set("open", .bool(open))
            _ = rt.flush()
            XCTAssertEqual(find(rt.root, "direct").style.hidden, !open)
            XCTAssertEqual(find(rt.root, "component").style.hidden, !open)
            XCTAssertEqual(find(rt.root, "row-1").style.hidden, open)
            XCTAssertEqual(find(rt.root, "row-2").style.hidden, !open)
            XCTAssertEqual(find(rt.root, "text").effectiveForeground, ColorRef(.string(open ? "#FF0000" : "#0000FF")))
        }
        XCTAssertEqual(rt.value(of: "log"), .list([.bool(true), .bool(false)]))
    }

    func testLineHeightInheritsLikeFont() throws {
        let rt = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("VStack { Text(\"a\").id(\"a\"); Text(\"b\").lineHeight(points: 20).id(\"b\") }.font(size: 14).lineHeight(1.3)"), trust: .untrusted))
        _ = rt.flush()
        var a: Element?, b: Element?
        rt.root.forEachDescendant { if $0.style.id == "a" { a = $0 } else if $0.style.id == "b" { b = $0 } }
        XCTAssertEqual(a?.effectiveFont.lineHeightMultiple ?? 0, 1.3, accuracy: 0.001)
        XCTAssertEqual(a?.effectiveFont.lineHeight(pointSize: 14) ?? 0, 18.2, accuracy: 0.01)
        XCTAssertEqual(b?.effectiveFont.lineHeightPoints, 20)
        XCTAssertNil(b?.effectiveFont.lineHeightMultiple)
        XCTAssertEqual(MemoryLayout<FontSpec>.size, 53)
    }

    func testChangingAnInheritedLineHeightLaysOutTheTextAgain() throws {
        final class LineMeasurer: TextMeasurer {
            func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
                CGSize(width: 40, height: element.effectiveFont.lineHeight(pointSize: 10) ?? 12)
            }
            func imageSize(_ element: Element) -> CGSize { .zero }
        }
        for modifier in ["lineHeight(loose ? 2 : 1)", "lineHeight(points: loose ? 20 : 10)"] {
            let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
            state loose = false
            VStack(spacing: 0) { HStack { Text("Note").id("note") } }.\(modifier)
            """), trust: .untrusted))
            let engine = LoomHostLayout(measurer: LineMeasurer())
            for (loose, height) in [(false, 10), (true, 20), (false, 10)] as [(Bool, CGFloat)] {
                runtime.set("loose", .bool(loose))
                _ = runtime.flush()
                engine.placePage(runtime, in: CGSize(width: 200, height: 200))
                XCTAssertEqual(find(runtime.root, "note").frame.height, height, "\(modifier) loose \(loose)")
            }
        }
    }
}
