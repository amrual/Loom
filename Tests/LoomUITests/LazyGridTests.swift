import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class LazyGridTests: LoomUITestCase {
    private func items(_ keys: [Int]) -> Value { .list(keys.map { .record(["id": .int($0)]) }) }

    private func make(_ source: String, keys: [Int], width: CGFloat = 347, height: CGFloat = 400, window windowed: Bool = true) throws -> LoomMacPageView {
        let view = try openPage(source, width: width, height: height, encoded: true)
        if windowed { keepWindow(view, deferred: true) }
        set(view, "items", items(keys))
        return view
    }

    private var moving: String { grid(animation: #".transition("grow|shrink").animation(.snappy)"#) }
    private var plain: String { grid() }
    private var reorderable: String { grid(onMove: #".onMove { emit("move", from, to) }"#) }

    private func grid(animation: String = "", onMove: String = "") -> String {
        """
        state items = []
        ScrollView {
            LazyGrid(columns: 3, spacing: 10, rowSpacing: 10) {
                for item in items key item.id {
                    Rect().fill("#3366cc").frame(width: 109, height: 100)\(animation).id("c\\(item.id)")
                }\(onMove)
            }
        }
        """
    }

    @discardableResult private func gridRows(_ view: LoomMacPageView) throws -> Element {
        view.updateNow()
        XCTAssertTrue(view.session.adoptFrames(view.runtime, placed: true))
        return try XCTUnwrap(view.runtime.lazyForEaches.first)
    }

    private func frame(_ view: LoomMacPageView, _ id: Int) -> CGRect? { view.element(id: "c\(id)")?.frame }

    func testRowStraddlingTheTopRealisesEveryColumn() throws {
        let view = try make(plain, keys: Array(0..<600))
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 2250)
        view.updateNow()
        let realised = Set(try gridRows(view).children.compactMap { $0.locals.last?.asInt })
        let row = Int(2250 / 110) * 3
        XCTAssertTrue(realised.isSuperset(of: [row, row + 1, row + 2]))
        for i in row..<(row + 12) { XCTAssertNotNil(view.attachmentLayers(id: "c\(i)").first, "cell \(i)") }
    }

    func testRemovingACellKeepsTheOthersLayersAndMovesThemAcrossRows() throws {
        let view = try make(moving, keys: Array(0..<9), window: false)
        let b = try XCTUnwrap(view.mountedLayer("c1"))
        let d = try XCTUnwrap(view.mountedLayer("c3"))
        let dStart = d.position
        set(view, "items", items(Array(1..<9)))
        XCTAssertTrue(view.element(id: "c1")?.renderObject === b)
        XCTAssertTrue(view.element(id: "c3")?.renderObject === d)
        XCTAssertEqual(frame(view, 1)?.origin, CGPoint(x: 0, y: 0))
        XCTAssertEqual(frame(view, 3)?.origin, CGPoint(x: 238, y: 0))
        let move = try XCTUnwrap(d.animation(forKey: "position"))
        XCTAssertEqual((move.value(forKey: "fromValue") as? NSValue)?.pointValue, dStart)
        XCTAssertTrue(move is CASpringAnimation)
        XCTAssertNotNil(b.animation(forKey: "position"))
    }

    func testDeletedCellShrinksAndInsertedCellGrows() throws {
        let view = try make(moving, keys: Array(0..<9), window: false)
        let a = try XCTUnwrap(view.mountedLayer("c0"))
        set(view, "items", items([100] + Array(1..<9)))
        XCTAssertNotNil(a.animation(forKey: "retireScale"))
        XCTAssertNotNil(a.animation(forKey: "retire"))
        let n = try XCTUnwrap(view.mountedLayer("c100"))
        XCTAssertNotNil(n.animation(forKey: "appear"))
    }

    func testCellsRealisedByScrollingDoNotAnimateIn() throws {
        let view = try make(moving, keys: Array(0..<600))
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 3000)
        view.updateNow()
        let row = Int(3000 / 110) * 3
        let l = try XCTUnwrap(view.attachmentLayers(id: "c\(row + 1)").first)
        XCTAssertNil(l.animationKeys())
        XCTAssertNil(l.animation(forKey: "appear"))
        XCTAssertNil(l.animation(forKey: "position"))
    }

    func testSecondUpdateRetargetsFromThePresentedPosition() throws {
        let view = try make(moving, keys: Array(0..<9), window: false)
        let d = try XCTUnwrap(view.mountedLayer("c4"))
        set(view, "items", items(Array(1..<9)))
        let mid = d.presentation()?.position ?? d.position
        set(view, "items", items(Array(2..<9)))
        let move = try XCTUnwrap(d.animation(forKey: "position"))
        let from = try XCTUnwrap((move.value(forKey: "fromValue") as? NSValue)?.pointValue)
        XCTAssertEqual(from.x, mid.x, accuracy: 0.5)
        XCTAssertEqual(from.y, mid.y, accuracy: 0.5)
        XCTAssertEqual(frame(view, 4)?.origin, CGPoint(x: 238, y: 0))
    }

    private func mouse(_ type: NSEvent.EventType, _ p: NSPoint, in view: LoomMacPageView) -> NSEvent { event(view, type, p, at: 0) }

    private func center(_ view: LoomMacPageView, _ id: Int) throws -> NSPoint {
        let r = view.rect(of: try XCTUnwrap(view.element(id: "c\(id)")))
        return NSPoint(x: r.midX, y: r.midY)
    }

    func testDraggingACellReordersAcrossRowsAndEmitsTheMove() throws {
        let view = try make(reorderable, keys: Array(0..<9))
        var moves: [String] = []
        view.onEmit = { name, args in moves.append(name + ":" + args.map { $0.text }.joined(separator: ",")) }
        let start = try center(view, 0)
        func liftedOrigin() throws -> CGPoint {
            view.updateNow()
            let host = try XCTUnwrap(view.display.liftRoot)
            let layer = try XCTUnwrap(view.attachmentLayers(id: "c0").first { $0.isDescendant(of: host) })
            return layer.convert(layer.bounds, to: host).origin
        }
        view.mouseDown(with: mouse(.leftMouseDown, start, in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, NSPoint(x: start.x + 6, y: start.y), in: view))
        XCTAssertEqual(rowHole(view), 0)
        let before = try liftedOrigin()
        let target = try center(view, 4)
        view.mouseDragged(with: mouse(.leftMouseDragged, target, in: view))
        XCTAssertEqual(rowHole(view), 4)
        let after = try liftedOrigin()
        XCTAssertEqual(after.x - before.x, target.x - start.x - 6, accuracy: 1)
        XCTAssertEqual(after.y - before.y, target.y - start.y, accuracy: 1)
        view.updateNow()
        XCTAssertEqual(frame(view, 1)?.origin, CGPoint(x: 0, y: 0))
        XCTAssertEqual(frame(view, 3)?.origin, CGPoint(x: 238, y: 0))
        XCTAssertEqual(frame(view, 0)?.origin, CGPoint(x: 119, y: 110))
        view.mouseUp(with: mouse(.leftMouseUp, target, in: view))
        let end = Date().addingTimeInterval(5)
        while Date() < end, moves.isEmpty { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005)) }
        XCTAssertEqual(moves, ["move:0,4"])
    }

    func testDraggingACellInAnEagerGridTakesTheColumnAndRowUnderThePointer() throws {
        let view = try make("""
        state items = []
        Grid(3, spacing: 10) {
            for item in items key item.id {
                Rect().fill("#3366cc").frame(width: 109, height: 100).id("c\\(item.id)")
            }.onMove { emit("move", from, to) }
        }
        """, keys: Array(0..<6))
        var moves: [String] = []
        view.onEmit = { name, args in moves.append(name + ":" + args.map { $0.text }.joined(separator: ",")) }
        let start = try center(view, 0)
        let sameRow = try center(view, 2), nextRow = try center(view, 4)
        view.mouseDown(with: mouse(.leftMouseDown, start, in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, NSPoint(x: start.x + 6, y: start.y), in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, sameRow, in: view))
        XCTAssertEqual(rowHole(view), 2)
        view.mouseDragged(with: mouse(.leftMouseDragged, nextRow, in: view))
        XCTAssertEqual(rowHole(view), 4)
        view.mouseUp(with: mouse(.leftMouseUp, nextRow, in: view))
        let end = Date().addingTimeInterval(5)
        while Date() < end, moves.isEmpty { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005)) }
        XCTAssertEqual(moves, ["move:0,4"])
    }

    func testDraggingACellInARightToLeftGridTakesTheColumnUnderThePointer() throws {
        let view = try make(reorderable, keys: Array(0..<9))
        view.userInterfaceLayoutDirection = .rightToLeft
        view.updateNow()
        XCTAssertEqual(frame(view, 0)?.origin, CGPoint(x: 238, y: 0))
        let start = try center(view, 0)
        let target = try center(view, 5)
        view.mouseDown(with: mouse(.leftMouseDown, start, in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, NSPoint(x: start.x - 6, y: start.y), in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, target, in: view))
        XCTAssertEqual(try displayedKeys(view, gridRows(view)), [1, 2, 3, 4, 5, 0, 6, 7, 8])
        XCTAssertEqual(frame(view, 0)?.origin, CGPoint(x: 0, y: 110))
        view.dropPress()
    }

    func testDraggingARowReordersAPlainLazyList() throws {
        let view = try make(Self.fixture("platform-scroll-reorder"), keys: Array(0..<500))
        let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
        XCTAssertTrue(fe.isLazy)
        XCTAssertLessThan(fe.children.count, 100)
        var moves: [String] = []
        view.onEmit = { name, args in moves.append(name + ":" + args.map { $0.text }.joined(separator: ",")) }
        let start = try center(view, 2)
        view.mouseDown(with: mouse(.leftMouseDown, start, in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, NSPoint(x: start.x, y: start.y + 25), in: view))
        XCTAssertNotNil(rowHole(view))
        let target = try center(view, 5)
        view.mouseDragged(with: mouse(.leftMouseDragged, target, in: view))
        view.updateNow()
        view.updateNow()
        XCTAssertEqual(frame(view, 3)?.minY, 80)
        view.mouseUp(with: mouse(.leftMouseUp, target, in: view))
        let end = Date().addingTimeInterval(5)
        while Date() < end, moves.isEmpty { RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.005)) }
        XCTAssertEqual(moves, ["move:2,5"])
    }

    private func displayedKeys(_ view: LoomMacPageView, _ fe: Element, all: Bool = false) throws -> [Int] {
        let page = try XCTUnwrap(view.runtime.pageSession), node = Value.int(Int(fe.node))
        let window: Value = .list([node, .int(0), .int(fe.rowCount)])
        if all { XCTAssertNotNil(page.accept([.string("projectChanges"), .list([window])])) }
        var r = try XCTUnwrap(page.handle?.observe([.string("rowOrder"), node, .int(0)]))
        _ = try XCTUnwrap(r.count())
        XCTAssertEqual(r.byte(), 1)
        var keys: [Int] = []
        while !r.isAtEnd {
            keys.append(try XCTUnwrap(r.value()?.asInt))
            _ = try XCTUnwrap(r.integer(8))
            _ = try XCTUnwrap(r.value())
        }
        if all { XCTAssertEqual(keys.count, fe.rowCount) }
        return keys
    }

    private func makeListWithFixedEnds() throws -> LoomMacPageView {
        let view = try make(Self.fixture("platform-scroll-fixed-ends"), keys: Array(0..<500))
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 4000)
        view.updateNow()
        let fe = try gridRows(view)
        XCTAssertFalse(fe.isLazyRowRealized(50))
        XCTAssertFalse(fe.isLazyRowRealized(499))
        let start = try center(view, 105)
        view.mouseDown(with: mouse(.leftMouseDown, start, in: view))
        view.mouseDragged(with: mouse(.leftMouseDragged, NSPoint(x: start.x, y: start.y + 25), in: view))
        view.updateNow()
        XCTAssertNotNil(view.display.liftRoot)
        return view
    }

    func testAutoscrolledDragStopsAtAFixedRowThatWasOffScreen() throws {
        let view = try makeListWithFixedEnds()
        let scroll = try XCTUnwrap(view.firstScroll())
        let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
        for _ in 0..<60 where scroll.scrollOffset.y > 0 {
            view.mouseDragged(with: mouse(.leftMouseDragged, NSPoint(x: 100, y: -100), in: view))
        }
        XCTAssertEqual(scroll.scrollOffset.y, 0)
        XCTAssertEqual(rowHole(view), 1)
        XCTAssertEqual(try displayedKeys(view, fe).prefix(3).map { $0 }, [0, 105, 1])
    }

    func testOneLongDragEventCrossesUnrealisedRowsUpToTheFixedRow() throws {
        for (y, hole) in [(CGFloat(-5000), 1), (CGFloat(21000), 498)] {
            let view = try makeListWithFixedEnds()
            let fe = try XCTUnwrap(view.runtime.lazyForEaches.first)
            view.mouseDragged(with: mouse(.leftMouseDragged, NSPoint(x: 100, y: y), in: view))
            XCTAssertEqual(rowHole(view), hole)
            let displayed = try displayedKeys(view, fe, all: true)
            var expected = Array(0..<500)
            expected.insert(expected.remove(at: 105), at: hole)
            XCTAssertEqual(displayed, expected)
            XCTAssertEqual(displayed.dropFirst(hole).first, 105)
            XCTAssertEqual(displayed.first, 0)
            XCTAssertEqual(displayed.last, 499)
        }
    }

    func testAccessibilityMoveUsesTheDataIndexOfALazyRow() throws {
        let labelled = #".id("c\(item.id)").accessibilityLabel("c\(item.id)")"#
        let view = try make(Self.fixture("platform-scroll-data-index").replacingOccurrences(of: #".id("c\(item.id)")"#, with: labelled), keys: Array(0..<500))
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 4000)
        view.updateNow()
        var moves: [String] = []
        view.onEmit = { name, args in moves.append(name + ":" + args.map { $0.text }.joined(separator: ",")) }
        XCTAssertNotNil(try gridRows(view).lazyRows?[105])
        let spoken = try XCTUnwrap(spokenElement(view) { $0.style.id == "c105" })
        let later = spoken.accessibilityCustomActions()?.first { $0.name == "Move Down" }
        XCTAssertEqual(later?.handler?(), true)
        XCTAssertEqual(moves, ["move:105,106"])
    }
}
