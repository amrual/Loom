import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ListUpdateAnimationTests: XCTestCase {
    static let source = """
    state items = []
    ScrollView {
        List(spacing: 0) {
            for item in items key item.id {
                Rect().fill(item.c).frame(height: item.h).fillWidth()
            }
        }
    }
    """

    func rows(_ ids: [Int], height: (Int) -> Double = { _ in 44 }) -> Value {
        .list(ids.map { .record(["id": .int($0), "c": .string("#3366cc"), "h": .double(height($0))]) })
    }

    func make(_ ids: [Int], source: String = ListUpdateAnimationTests.source) throws -> (LoomMacPageView, NSWindow) {
        let view = try openPage(source, width: 400, height: 600, encoded: true)
        view.structuralAnimation = 0.2
        let window = makeWindow(view, style: [.titled])
        set(view, "items", rows(ids))
        return (view, window)
    }

    func rowLayers(_ view: LoomMacPageView) -> [Int: CALayer] {
        var out: [Int: CALayer] = [:]
        func visit(_ e: Element) {
            if e.kind == .group, e.parent?.isLazy == true, e.locals.count >= 2, case let .record(r) = e.locals[e.locals.count - 2], let id = r["id"]?.asInt {
                for c in e.children { if let l = c.renderObject as? CALayer { out[id] = l } }
            }
            e.children.forEach(visit)
        }
        visit(view.tree)
        return out
    }

    func testFirstPopulationAndScrollingDoNotFade() throws {
        let (view, window) = try make([])
        defer { window.close() }
        set(view, "items", rows(Array(0..<200)))
        for (id, l) in rowLayers(view) { XCTAssertNil(l.animation(forKey: "appear"), "row \(id)") }
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 3000)
        for (id, l) in rowLayers(view) { XCTAssertNil(l.animation(forKey: "appear"), "scrolled row \(id)") }
    }

    func testGrowingRowKeepsItsBitmapAtTheTopEdge() throws {
        let (view, window) = try make(Array(0..<10))
        defer { window.close() }
        set(view, "items", rows(Array(0..<10)) { $0 == 3 ? 88 : 44 })
        let row = try XCTUnwrap(rowLayers(view)[3])
        let keys = row.animationKeys() ?? []
        XCTAssertTrue(keys.contains { let p = (row.animation(forKey: $0) as? CABasicAnimation)?.keyPath; return p == "bounds.size.height" || p == "bounds" }, "the height animates")
        XCTAssertTrue(keys.contains { (row.animation(forKey: $0) as? CABasicAnimation)?.keyPath == "position" })
        XCTAssertEqual(row.contentsGravity, .bottomLeft, "LoomMacPageView is flipped: bottomLeft pins the bitmap to the visual top")
    }
}
