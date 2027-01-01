import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class LayoutOptimizationTests: XCTestCase {
    private final class Measurer: TextMeasurer {
        var onText: ((Element, CGFloat) -> Void)?

        func measureText(_ element: Element, maxWidth: CGFloat) -> CGSize {
            onText?(element, maxWidth)
            let width = CGFloat(element.style.text.utf8.count) * 7.25
            if width <= maxWidth { return CGSize(width: width, height: 13.5) }
            return CGSize(width: maxWidth, height: 13.5 * (width / max(1, maxWidth)).rounded(.up))
        }

        func imageSize(_ element: Element) -> CGSize { .zero }
    }

    private func assertFrame(_ actual: CGRect, _ expected: CGRect, at path: String, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(actual.origin.x.bitPattern, expected.origin.x.bitPattern, "\(path) x", file: file, line: line)
        XCTAssertEqual(actual.origin.y.bitPattern, expected.origin.y.bitPattern, "\(path) y", file: file, line: line)
        XCTAssertEqual(actual.size.width.bitPattern, expected.size.width.bitPattern, "\(path) width", file: file, line: line)
        XCTAssertEqual(actual.size.height.bitPattern, expected.size.height.bitPattern, "\(path) height", file: file, line: line)
    }

    private func clearDirty(_ element: Element) {
        element.dirty = []
        for child in element.children { clearDirty(child) }
    }

    func testTextCallbacksKeepTheirOrderAcrossReentrantMeasurementAndPlacement() throws {
        let runtime = try loomRuntime("""
        VStack {
            Text("outer").frame(width: 17.5).padding(h: 1.25)
            Text("inner")
        }
        """)
        let outer = runtime.root.children[0], inner = runtime.root.children[1]
        let measurer = Measurer()
        let engine = LoomHostLayout(measurer: measurer)
        var texts: [String] = []
        var widths: [CGFloat] = []
        var nested: CGSize?
        var placement: CGRect?
        let proposal = CGSize(width: 100, height: CGFloat.infinity)
        measurer.onText = { element, width in
            texts.append(element.style.text)
            widths.append(width)
            if element === outer, nested == nil { nested = engine.probe(runtime, inner, proposal) }
            if let placement = placement, element === outer {
                self.assertFrame(element.frame, placement, at: "outer placement callback")
                XCTAssertTrue(element.needsLayout)
                XCTAssertTrue(element.subtreeNeedsLayout)
                element.invalidateLayout()
            }
        }
        defer { measurer.onText = nil }

        let measured = CGSize(width: 17.5, height: 40.5)
        XCTAssertEqual(engine.probe(runtime, outer, proposal), measured)
        XCTAssertEqual(nested, CGSize(width: 36.25, height: 13.5))
        XCTAssertEqual(engine.probe(runtime, outer, proposal), measured)
        XCTAssertEqual(engine.probe(runtime, inner, CGSize(width: CGFloat.infinity, height: CGFloat.infinity)), nested)
        let nonfinite = CGSize(width: CGFloat.nan, height: CGFloat.nan)
        XCTAssertEqual(engine.probe(runtime, outer, nonfinite), measured)
        XCTAssertEqual(engine.probe(runtime, outer, nonfinite), measured)
        XCTAssertEqual(engine.measureCount, 5)

        clearDirty(runtime.root)
        let frame = CGRect(x: -0.0, y: 4, width: 17.5, height: 40.5)
        outer.styleStamp &+= 1
        placement = frame
        engine.place(runtime, outer, frame)
        XCTAssertFalse(outer.needsLayout)
        XCTAssertFalse(outer.subtreeNeedsLayout)
        XCTAssertEqual(outer.frame.origin.x.bitPattern, CGFloat(-0.0).bitPattern)
        XCTAssertTrue(outer.dirty.contains(.moved))
        engine.place(runtime, outer, frame)
        XCTAssertFalse(outer.needsLayout)
        XCTAssertFalse(outer.subtreeNeedsLayout)
        clearDirty(runtime.root)
        engine.place(runtime, outer, CGRect(x: 0, y: 4, width: 17.5, height: 40.5))
        XCTAssertEqual(outer.frame.origin.x.bitPattern, CGFloat(0).bitPattern)
        XCTAssertFalse(outer.dirty.contains(.moved))
        XCTAssertEqual(engine.measureCount, 5)
        XCTAssertEqual(texts, ["outer", "inner", "inner", "outer", "outer", "outer"])
        XCTAssertEqual(widths, [15, 100, .infinity, 15, 15, 15])
    }

    func testTextPlacementCanReenterLayout() throws {
        let document = try LoomCompiler.compile("""
        VStack { HStack { Text("outer") } }
        """)
        let runtime = LoomRustSession(document: document)
        let root = try XCTUnwrap(runtime.root, "placement re-entry root")
        let parent = try XCTUnwrap(root.children.first, "placement re-entry parent")
        let text = try XCTUnwrap(parent.children.first, "placement re-entry text")
        let nested = LoomRustSession(document: try LoomCompiler.compile("Text(\"nested\")"))
        let measurer = Measurer()
        let engine = LoomHostLayout(measurer: measurer)
        engine.placePage(runtime, in: CGSize(width: 100, height: 50), realizedRowsOnly: true)
        clearDirty(root)

        let frame = CGRect(x: 3, y: 4, width: 18, height: 27)
        measurer.onText = { element, _ in
            guard element.style.text == "outer" else { return }
            engine.placePage(nested, in: CGSize(width: 60, height: 20), realizedRowsOnly: true)
        }
        defer { measurer.onText = nil }

        engine.place(runtime, text, frame)
        assertFrame(text.frame, frame, at: "placement re-entry outer text")
        for (name, ancestor) in [("parent", parent), ("root", root)] {
            XCTAssertFalse(ancestor.needsLayout, "placement re-entry \(name) needsLayout")
            XCTAssertFalse(ancestor.subtreeNeedsLayout, "placement re-entry \(name) subtreeNeedsLayout")
        }
        assertFrame(nested.root.frame, CGRect(x: 0, y: 0, width: 60, height: 20), at: "placement re-entry nested text")
    }

    func testPlacementAppliesNegativeMarginsAndClampsSize() throws {
        let engine = LoomHostLayout(measurer: Measurer())
        let frame = CGRect(x: 3, y: 4, width: 12, height: 8)
        let cases: [(name: String, margin: String, expected: CGRect)] = [
            ("negative leading margin", "leading: -5", CGRect(x: -2, y: 4, width: 17, height: 8)),
            ("negative top margin", "top: -6", CGRect(x: 3, y: -2, width: 12, height: 14)),
            ("margin larger than frame", "top: 9, leading: 13", CGRect(x: 16, y: 13, width: 0, height: 0))
        ]
        for test in cases {
            let runtime = try loomRuntime("Text(\"margin\").margin(\(test.margin))")
            engine.place(runtime, runtime.root, frame)
            XCTAssertEqual(runtime.root.frame, test.expected, test.name)
        }
    }

    func testTextPlacementKeepsInfiniteWidthAndAppliesMarginBeforePadding() throws {
        let runtime = try loomRuntime("""
        Text("wide").padding(h: 2.25, v: 1).margin(top: 1.5, leading: 3.25, bottom: 2.5, trailing: 4.75)
        """)
        let text = try XCTUnwrap(runtime.root)
        let measurer = Measurer()
        let engine = LoomHostLayout(measurer: measurer)
        var widths: [CGFloat] = []
        measurer.onText = { element, width in
            XCTAssertEqual(element.style.text, "wide")
            widths.append(width)
        }

        engine.place(runtime, text, CGRect(x: 1, y: 2, width: CGFloat.infinity, height: 12))
        assertFrame(text.frame, CGRect(x: 4.25, y: 3.5, width: CGFloat.infinity, height: 8), at: "wide text")
        engine.place(runtime, text, CGRect(x: 1, y: 2, width: 18, height: 12))
        assertFrame(text.frame, CGRect(x: 4.25, y: 3.5, width: 10, height: 8), at: "wide text resized")
        engine.place(runtime, text, CGRect(x: 1, y: 2, width: 7, height: 12))
        assertFrame(text.frame, CGRect(x: 4.25, y: 3.5, width: 0, height: 8), at: "wide text clamped")
        XCTAssertEqual(widths.map(\.bitPattern), [CGFloat.greatestFiniteMagnitude, 5.5, 0].map(\.bitPattern))
        XCTAssertEqual(engine.measureCount, 0)
    }
}
