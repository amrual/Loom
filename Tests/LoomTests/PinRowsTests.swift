import Foundation
import LoomCompiler
@testable import LoomCore
import XCTest

final class PinRowsTests: XCTestCase {
    func testOnlyTheHeaderOfAMixedRowMoves() throws {
        let document = try LoomCompiler.compile("ScrollView { List(spacing: 0) { for i in range(20) key i { Rect().frame(height: 30).sticky(); Rect().frame(height: 44) } } }.fillWidth().fillHeight()")
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .app))
        XCTAssertTrue(LoomHostLayout(measurer: FixedMeasurer()).placePage(runtime, in: CGSize(width: 200, height: 300)))
        let list = try XCTUnwrap(runtime.lazyForEaches.first)
        list.verticalListPlace?.scroll.scrollOffset.y = 10
        let row = try XCTUnwrap(list.pinnedHeader?.row)
        XCTAssertNil(list.pinnedShift(of: row))
        XCTAssertEqual(row.layoutChildren.map { $0.parent?.pinnedShift(of: $0) }, [10, nil])
    }

    func testListGeometryFollowsRowKeys() throws {
        let document = try LoomCompiler.compile("""
        state rows = range(20)
        state salt = 0
        ScrollView { List(spacing: 0) { for row in rows key row + salt { Rect().frame(height: 50).fillWidth() }.rowHeight(50) } }.fillWidth().fillHeight()
        """)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .app))
        let engine = LoomHostLayout(measurer: FixedMeasurer())
        func layout() {
            _ = runtime.flush()
            XCTAssertTrue(engine.placePage(runtime, in: CGSize(width: 200, height: 300)))
        }
        layout()
        let root = try XCTUnwrap(runtime.root)
        let scroll = try XCTUnwrap(root.firstScrollDescendant)
        func rows() throws -> Element {
            let list = try XCTUnwrap(runtime.lazyForEaches.first)
            XCTAssertTrue(list.verticalListPlace?.scroll === scroll)
            return list
        }
        let first = try rows()
        XCTAssertEqual(first.rowOffsets.count, 20)
        XCTAssertEqual(first.rowHeightList, Array(repeating: CGFloat(50), count: 20))
        XCTAssertEqual(runtime.lazyIndex(of: .int(7), in: first), 7)
        XCTAssertEqual(first.rowOffsets[7], 350)
        let items = (0 ..< 20).map { Value.int($0) }
        runtime.set("rows", .list([items[7]] + items.enumerated().filter { $0.offset != 7 }.map(\.element)))
        layout()
        let swapped = try rows()
        XCTAssertEqual(runtime.lazyIndex(of: .int(7), in: swapped), 0)
        XCTAssertEqual(runtime.lazyIndex(of: .int(0), in: swapped), 1)
        XCTAssertEqual(swapped.rowOffsets[0], 0)
        runtime.set("salt", .int(10))
        layout()
        let salted = try rows()
        XCTAssertNil(runtime.lazyIndex(of: .int(0), in: salted))
        XCTAssertEqual(runtime.lazyIndex(of: .int(17), in: salted), 0)
        XCTAssertEqual(runtime.lazyIndex(of: .int(10), in: salted), 1)
        let kept = try rows()
        XCTAssertEqual(runtime.lazyIndex(of: .int(17), in: kept), 0)
        XCTAssertEqual(runtime.lazyIndex(of: .int(16), in: kept), 7)
        XCTAssertEqual(kept.rowOffsets[7], 350)
    }

    func testNativePinBindingsFollowThePageAcrossClipEdgesInBothDirections() throws {
        let folder = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Fixtures")
        let rows = try String(contentsOf: folder.appendingPathComponent("row-pin-source-list.loom"), encoding: .utf8)
        let list = LoomRustSession(document: try LoomCompiler.compile(rows.replacingOccurrences(of: "__rows__", with: "40")), trust: .app)
        let source = try String(contentsOf: folder.appendingPathComponent("row-pin-bottom-level.loom"), encoding: .utf8)
        let overlay = LoomRustSession(document: try LoomCompiler.compile(source.replacingOccurrences(of: "bottom: 7", with: "bottom: 7.25")), trust: .app)
        let pins = LoomPinLayers()
        pins.source = try XCTUnwrap(list.handle).id
        var now = 1.0
        let points = [0.0, 0.25, 19.75, 20, 20.5, 350, 352.75, 353, 353.25, 400, 400.25, 400.5, 400.75, 605, 607, 650]
        for scale in [1.0, 2, 1.5] {
            for y in points + points.reversed() {
                now += 0.01
                let surface: [Value] = [.int(200), .int(300), .double(now), .double(scale), .int(1), .int(0), .null, .int(0)]
                if pins.sourceScroll == nil {
                    XCTAssertTrue(list.render(surface, []))
                    pins.presentation = .list([])
                } else {
                    pins.presentation = .list([.int(try XCTUnwrap(pins.sourceScroll)), .double(y), .bool(true), .bool(false), .list([]), .list([])])
                }
                XCTAssertTrue(overlay.render(surface, [], pins: pins))
                XCTAssertEqual(pins.layers.count, 3)
                for id in pins.layers.keys {
                    var view = try XCTUnwrap(overlay.request([.string("presentation"), .int(Int(truncatingIfNeeded: id)), .int(0)], observing: true))
                    XCTAssertEqual(try XCTUnwrap(pins.shift(id)), try XCTUnwrap(view.rect()).minY, accuracy: 0.0001, "offset \(y), scale \(scale)")
                }
                pins.presented()
            }
        }
    }

    func testFirstScrollHonoursFits() {
        let fits = Element(node: 5, kind: .fits)
        let rect = Element(node: 6, kind: .rect)
        let scroll = Element(node: 7, kind: .scroll)
        rect.parent = fits
        scroll.parent = fits
        fits.children = [rect, scroll]
        fits.fitsChoice = 0
        XCTAssertNil(fits.firstScrollDescendant)
        fits.fitsChoice = 1
        XCTAssertTrue(fits.firstScrollDescendant === scroll)
    }

}
