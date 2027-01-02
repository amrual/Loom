import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class RenderedInspectionTests: XCTestCase {
    private final class Layer: LoomHostLayer {
        var frame: CGRect
        var bounds = CGRect.zero
        var isHidden = false

        init(_ frame: CGRect) { self.frame = frame }

        func removeFromSuperlayer() {}
    }

    private func root(_ source: String) throws -> Element {
        let session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroTextMeasurer())
        _ = session.layout(in: CGSize(width: 100, height: 80))
        return session.runtime.root
    }

    func testEnumerationHonorsVisibilityChoiceAndLimit() throws {
        let root = try root("""
        VStack {
            ViewThatFits {
                Rect().frame(width: 150, height: 12).id("wide")
                Rect().frame(width: 50, height: 12).id("fits")
            }
            VStack { Rect().id("inside") }.hidden(true)
            Rect().id("last")
        }
        """)
        let named: (Element) -> Bool = { !$0.style.id.isEmpty }
        XCTAssertEqual(RenderedInspection.elements(in: root, limit: 10, where: named).map { $0.style.id }, ["fits", "last"])
        XCTAssertEqual(RenderedInspection.elements(in: root, limit: 1, where: named).first?.style.id, "fits")
        XCTAssertTrue(RenderedInspection.elements(in: root, limit: 0, where: named).isEmpty)
    }

    func testLazyRowUnitesDrawnChildrenAndIgnoresEmptyFrames() throws {
        let document = try LoomCompiler.compile("""
        List(spacing: 0) {
            for i in range(40) key i {
                Rect().frame(width: 100, height: 15)
                Rect().frame(width: 100, height: 10)
                Rect().frame(width: 0, height: 0)
            }
        }.frame(width: 100, height: 80)
        """)
        let session = LoomLayoutSession(document: document, measurer: ZeroTextMeasurer(), visibleRowsOnly: true)
        _ = session.layout(in: CGSize(width: 100, height: 80))
        let list = try XCTUnwrap(session.runtime.lazyForEaches.first)
        let row = try XCTUnwrap(list.lazyRows?[1] ?? nil)
        XCTAssertEqual(RenderedInspection.frame(row, presentation: { _ in nil }), CGRect(x: 0, y: 25, width: 100, height: 25))
        let children = row.layoutChildren
        guard children.count == 3 else { return XCTFail("Expected three children") }
        children[0].renderObject = Layer(CGRect(x: 30, y: 10, width: 20, height: 10))
        children[1].renderObject = Layer(CGRect(x: 20, y: 25, width: 10, height: 15))
        children[2].renderObject = Layer(.zero)
        XCTAssertEqual(RenderedInspection.frame(row, presentation: { $0.frame }), CGRect(x: 20, y: 10, width: 30, height: 30))
    }

    func testInvalidPresentationFallsBackToAncestorMotion() throws {
        let root = try root("""
        VStack { Rect().frame(width: 40, height: 20) }.frame(width: 100, height: 80)
        """)
        let leaf = try XCTUnwrap(root.children.first)
        root.renderObject = Layer(root.frame.offsetBy(dx: 11, dy: -12))
        leaf.renderObject = Layer(CGRect(x: CGFloat.infinity, y: 2, width: 3, height: 4))
        let laidOut = LoomFocusTraversal.absoluteFrame(leaf)
        XCTAssertEqual(RenderedInspection.frame(leaf, presentation: { $0.frame }), laidOut.offsetBy(dx: 11, dy: -12))
        XCTAssertEqual(RenderedInspection.frame(leaf, presentation: { _ in nil }), laidOut)
    }
}
