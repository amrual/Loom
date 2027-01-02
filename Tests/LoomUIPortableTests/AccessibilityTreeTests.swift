#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
import LoomNavigation
@_spi(LoomDesktop) @testable import LoomUI
import XCTest

final class AccessibilityTreeTests: XCTestCase {
    private func moves(_ source: String, everywhere: Bool, mounted: Bool = true) throws -> [String: [CGFloat]] {
        let frame = CGRect(x: 0, y: 0, width: 400, height: 400)
        let view = LoomView(document: try LoomCompiler.compile("VStack { \(source) }"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: frame, trust: .app)
        let window = LoomViewWindow(size: frame.size)
        if mounted { window.root.addSubview(view) }
        view.updateNow()
        let row = try XCTUnwrap(view.element(id: "row"))
        let scrolls = try ["strip", "list", "page"].map { try XCTUnwrap(view.element(id: $0)) }
        view.reveal(row, allScrollAncestors: everywhere)
        let moved = scrolls.compactMap { scroll -> (String, [CGFloat])? in
            let distance = scroll.kind == .hscroll ? scroll.scrollOffset.x : scroll.scrollOffset.y
            return distance == 0 ? nil : (scroll.style.id, [distance])
        }
        _ = window
        return Dictionary(uniqueKeysWithValues: moved)
    }

    private func row(above: Int, height: Int = 20, left: Int = 0, width: Int = 20) -> String {
        """
        ScrollView {
            VStack(spacing: 0, alignment: .leading) {
                Rect().frame(width: 10, height: 300)
                ScrollView {
                    VStack(spacing: 0, alignment: .leading) {
                        Rect().frame(width: 10, height: \(above))
                        ScrollView(.horizontal) {
                            HStack(spacing: 0) {
                                Rect().frame(width: \(left), height: 10)
                                Rect().frame(width: \(width), height: \(height)).id("row")
                                Rect().frame(width: 500, height: 10)
                            }
                        }.frame(width: 100, height: \(height)).id("strip")
                        Rect().frame(width: 10, height: 500)
                    }
                }.frame(width: 100, height: 100).id("list")
                Rect().frame(width: 10, height: 500)
            }
        }.frame(width: 100, height: 200).id("page")
        """
    }

    func testRevealStopsAtTheNearestList() throws {
        XCTAssertEqual(try moves(row(above: 90, left: 90), everywhere: false), ["strip": [10], "list": [10]])
        XCTAssertEqual(try moves(row(above: 90, left: 90), everywhere: true), ["strip": [10], "list": [10], "page": [200]])
        XCTAssertEqual(try moves(row(above: 40, left: 40), everywhere: false), [:])
        XCTAssertEqual(try moves(row(above: 40, left: 40), everywhere: true), ["page": [160]])
    }

    func testAViewLargerThanTheListShowsItsStart() throws {
        XCTAssertEqual(try moves(row(above: 30, height: 150, left: 40, width: 250), everywhere: false), ["strip": [40], "list": [30]])
        XCTAssertEqual(try moves(row(above: 0, height: 150), everywhere: false), [:])
    }

    func testRevealEndsWhenTheRowIsGone() throws {
        XCTAssertEqual(try moves(row(above: 90, left: 90), everywhere: true, mounted: false), [:])
        XCTAssertEqual(try moves(row(above: 90, left: 90), everywhere: false, mounted: false), ["strip": [10], "list": [10]])
    }
}
#endif
