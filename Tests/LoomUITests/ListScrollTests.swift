import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ListScrollTests: XCTestCase {
    func value(_ heights: [(Int, Double)]) -> Value { .list(heights.map { .record(["id": .int($0.0), "c": .string($0.0 % 2 == 0 ? "#3366cc" : "#66cc33"), "h": .double($0.1)]) }) }

    func make(_ rows: [(Int, Double)], spacing: Int) throws -> (LoomMacPageView, NSWindow) {
        let source = try Self.fixture("list-scroll-variable-heights").replacingOccurrences(of: "SPACING", with: String(spacing))
        let view = try openPage(source, width: 400, height: 600, encoded: true)
        let window = makeWindow(view, style: [.titled])
        set(view, "items", value(rows)); XCTAssertTrue(adoptPlacedRows(view))
        return (view, window)
    }

    func rowLayers(_ view: LoomMacPageView) -> [Int: CGRect] {
        var frames: [Int: CGRect] = [:]
        for row in view.renderedRows() {
            guard let key = row.key.asInt, let layer = view.attachmentLayer(id: "row\(key)"), layer.superlayer != nil else { continue }
            frames[row.index] = layer.convert(layer.bounds, to: view.content).offsetBy(dx: 0, dy: view.pageScroll?.scrollOffset.y ?? 0)
        }
        return frames
    }

    func checkPlacement(_ view: LoomMacPageView, spacing: CGFloat, waiting: CGFloat? = nil, _ context: String) {
        guard let fe = view.rowLayout(in: "feed"), let n = fe.count else { return XCTFail("no lazy list") }
        let mounted = view.renderedRows(), top = view.pageScroll?.scrollOffset.y ?? 0
        for row in mounted {
            let i = row.index
            XCTAssertEqual(row.rect.minY + top - fe.originY, fe.rowOffsets[i], accuracy: 0.01, "\(context) row \(i)")
            XCTAssertEqual(row.rect.height, fe.rowHeightList[i], accuracy: 0.01, "\(context) row \(i)")
        }
        XCTAssertEqual(fe.displayedKeys.keys.min(), mounted.map(\.index).min(), context)
        XCTAssertEqual(fe.displayedKeys.keys.max(), mounted.map(\.index).max(), context)
        var y: CGFloat = 0, guess = waiting
        for i in 0..<n {
            if abs(fe.rowOffsets[i] - y) > 0.01 { return XCTFail("\(context): offset \(i) is \(fe.rowOffsets[i]), expected \(y)") }
            let h = fe.rowHeightList[i]
            if h.bitPattern == 0, fe.displayedKeys[i] == nil, i + 1 < n {
                let height = fe.rowOffsets[i + 1] - y - spacing
                XCTAssertEqual(height, guess ?? height, accuracy: 0.01, "\(context): row \(i) has the height of every row that waits")
                guess = height
                y += height + spacing
            } else { y += h + (i + 1 < n ? spacing : 0) }
        }
    }

    func testScrollWithinVisibleRowsKeepsTheirLayersUntilTheNextBoundary() throws {
        let rows = (0..<100).map { ($0, 44.0) }
        let (view, window) = try make(rows, spacing: 0)
        defer { window.close() }
        let scroll = try XCTUnwrap(view.firstScroll())
        let layer = try XCTUnwrap(view.attachmentLayer(id: "row2"))
        view.scroll(scroll, by: 77)
        let renders = view.renderPasses
        let layers = rowLayers(view)
        view.scroll(scroll, by: 1)
        XCTAssertEqual(view.renderPasses, renders)
        XCTAssertEqual(rowLayers(view), layers)
        XCTAssertEqual(layer.convert(layer.bounds, to: view.content).minY - 118, -78, accuracy: 0.01)
        view.scroll(scroll, by: 50)
        XCTAssertGreaterThan(view.renderPasses, renders)
        XCTAssertEqual(layer.convert(layer.bounds, to: view.content).minY - 118, -128, accuracy: 0.01)
        checkPlacement(view, spacing: 0, waiting: 44, "after crossing the next row boundary")
    }

    func testARowInUseStaysWhenItsListScrollsAway() throws {
        for row in ["ScrollView(.horizontal) { HStack { Rect().frame(width: 2000, height: 40) } }", "ScrollView { Rect().frame(height: 2000) }", "TextField(\"\", text: $typed)"] {
            let view = try rendered("state typed = \"\"\nScrollView { List(spacing: 0) { for r in range(2000) key r { \(row).frame(height: 40).id(str(r)) } } }", width: 300, height: 400), window = makeWindow(view, style: [.titled])
            defer { window.close() }
            let list = try XCTUnwrap(view.firstScroll())
            func scroll(to offset: CGFloat) {
                view.scroll(list, by: offset - list.scrollOffset.y)
                XCTAssertTrue(adoptPlacedRows(view))
            }
            scroll(to: 0)
            let used = try XCTUnwrap(view.element(id: "2")), inner = used.kind.isScroll ? used : nil
            if let inner { view.scroll(inner, by: 700) } else { XCTAssertTrue(view.focusField(id: "2")) }
            let typing = window.firstResponder
            for offset in [20_000, 0] as [CGFloat] {
                scroll(to: offset)
                XCTAssertTrue(view.element(id: "2") === used, "\(row) \(offset)")
                XCTAssertEqual(inner?.scrollPosition ?? 700, 700, "\(row) \(offset)")
                XCTAssertTrue(window.firstResponder === typing, "\(row) \(offset)")
                XCTAssertLessThan(view.renderedRows().count, 80, "\(row) \(offset)")
            }
            if let inner { view.scroll(inner, by: -700) } else { window.makeFirstResponder(nil) }
            scroll(to: 20_000)
            XCTAssertNil(view.element(id: "2"), row)
        }
    }

    func testRealizingRetiredInteriorRowRepairsItsLayer() throws {
        let (view, window) = try make((0..<100).map { ($0, 44) }, spacing: 0)
        defer { window.close() }
        let coverage = try XCTUnwrap(view.rowLayout(in: "feed")).displayedKeys.keys.sorted()
        XCTAssertGreaterThan(coverage.count, 4)
        let index = coverage[2]
        let original = try XCTUnwrap(rowLayers(view)[index])
        var rows = (0..<100).map { ($0, 44.0) }
        rows[index].1 = 0
        set(view, "items", value(rows))
        XCTAssertNil(rowLayers(view)[index])
        XCTAssertNotNil(rowLayers(view)[index + 1])
        rows[index].1 = 44
        set(view, "items", value(rows))
        XCTAssertEqual(rowLayers(view)[index], original)
    }

    func testLayerBackedListKeepsIndividualTextLayers() throws {
        let source = try Self.fixture("list-scroll-painted-text")
        let document = try LoomCompiler.compile(source)
        let view = openPage(document: document, frame: NSRect(x: 0, y: 0, width: 240, height: 100), rendersInitially: false)
        view.updateNow()
        let title = try XCTUnwrap(view.attachmentLayers(id: "First").first)
        XCTAssertTrue(title.contents != nil || title.sublayers?.contains { $0 is LiveTextLayer && $0.contents != nil } == true)
    }

    func testSyncScrollingMatchesAFreshViewAtEveryStop() throws {
        var rng = SystemRandomNumberGenerator()
        for spacing in [0, 4] {
            var rows: [(Int, Double)] = (0..<600).map { ($0, [44, 44, 60, 30, 22, 90, 0][Int.random(in: 0..<7, using: &rng)]) }
            let (view, window) = try make(rows, spacing: spacing)
            defer { window.close() }
            guard let s = view.firstScroll() else { return XCTFail("no scroll") }
            var nextId = 10_000
            for round in 0..<30 {
                let steps = Int.random(in: 1...40, using: &rng)
                let step = CGFloat(Int.random(in: -40...60, using: &rng))
                for _ in 0..<steps { view.scroll(s, by: step) }
                if round % 5 == 4 {
                    let at = Int.random(in: 0..<rows.count, using: &rng)
                    if Bool.random(using: &rng) {
                        rows.insert((nextId, 50), at: at)
                        nextId += 1
                    } else {
                        rows.remove(at: at)
                    }
                    set(view, "items", value(rows))
                }
                checkPlacement(view, spacing: CGFloat(spacing), "spacing \(spacing) round \(round)")
                let top = s.scrollOffset.y, bottom = top + 600
                let a = rowLayers(view)
                view.runtime.invalidateAllLayout()
                view.updateNow()
                XCTAssertEqual(s.scrollOffset.y, top, "spacing \(spacing) round \(round): offset kept by a full layout")
                let b = rowLayers(view)
                var compared = 0
                for (i, f) in b where f.maxY > top && f.minY < bottom {
                    XCTAssertEqual(a[i], f, "spacing \(spacing) round \(round): visible row \(i) layer")
                    compared += 1
                }
                XCTAssertGreaterThan(compared, 0, "spacing \(spacing) round \(round)")
            }
        }
    }

    func testReleasedEmptyRowsKeepZeroHeightInAFullLayout() throws {
        let rows: [(Int, Double)] = (0..<1500).map { ($0, $0 % 3 == 1 ? 0 : 44) }
        let (view, window) = try make(rows, spacing: 0)
        defer { window.close() }
        guard let s = view.firstScroll() else { return XCTFail("no list") }
        for _ in 0..<300 { view.scroll(s, by: 40) }
        XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertNil(view.rowLayout(in: "feed")?.displayedKeys[1], "the first empty row is released")
        let top = s.scrollOffset.y
        let before = rowLayers(view)
        let offsets = try XCTUnwrap(view.rowLayout(in: "feed")).rowOffsets
        view.runtime.invalidateAllLayout()
        view.updateNow(); XCTAssertTrue(adoptPlacedRows(view))
        XCTAssertEqual(s.scrollOffset.y, top)
        XCTAssertEqual(view.rowLayout(in: "feed")?.rowOffsets, offsets, "a full layout keeps every offset")
        XCTAssertEqual(rowLayers(view), before, "and every row layer")
        checkPlacement(view, spacing: 0, "after a full layout")
    }

    func testRealizedSpanFollowsRealizeAndUnrealize() throws {
        let (view, window) = try make((0..<2000).map { ($0, 44) }, spacing: 0)
        defer { window.close() }
        guard let s = view.firstScroll() else { return XCTFail("no list") }
        for _ in 0..<200 { view.scroll(s, by: 37) }
        XCTAssertTrue(adoptPlacedRows(view))
        let indices = view.renderedRows().map(\.index)
        let keys = try XCTUnwrap(view.rowLayout(in: "feed")).displayedKeys.keys
        XCTAssertEqual(keys.min(), indices.min())
        XCTAssertEqual(keys.max(), indices.max())
        let keep = CGFloat(600 * (1 + 2 * 4)) / 44 + 8
        XCTAssertLessThanOrEqual(CGFloat(keys.count), keep, "stale rows are released while idle")
    }
}
