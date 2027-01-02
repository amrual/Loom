import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class LazyRowWindowTests: XCTestCase {
    private var session: LoomLayoutSession!

    private func list(_ source: String, without removed: [Int] = []) throws -> Element {
        session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroTextMeasurer(), visibleRowsOnly: true)
        session.runtime.restoreDeferredFlush()
        let list = try XCTUnwrap(session.runtime.lazyForEaches.first)
        for index in 0..<list.rowCount { session.runtime.realize(list, row: index) }
        _ = session.runtime.flush()
        session.engine.placePage(session.runtime, in: CGSize(width: 200, height: 200), realizedRowsOnly: true)
        for index in removed { session.runtime.unrealize(list, row: index) }
        return list
    }

    func testTheSearchFindsTheSameRowAsAWalkFromTheTop() {
        let offsets: [CGFloat] = [0, 12, 12, 12, 30.5, 31, 80, 80, 200]
        for y in stride(from: CGFloat(-5), through: 210, by: 0.5) {
            let next = offsets.firstIndex { $0 >= y } ?? offsets.count
            XCTAssertEqual(LoomRowSearch.first(atOrAfter: y, in: offsets), next, "\(y)")
        }
        XCTAssertEqual(LoomRowSearch.first(atOrAfter: 4, in: []), 0)
    }

    func testAWindowIncludesPaddingOnBothSidesOfTheViewport() {
        let window = LoomRowWindow(top: 1000, viewport: 400, padding: 0.25)
        XCTAssertEqual([window.lower, window.upper], [900, 1500])
        let unpadded = LoomRowWindow(top: 1000, viewport: 400, padding: 0)
        XCTAssertEqual([unpadded.lower, unpadded.upper], [1000, 1400])
    }

    func testAWindowStartsOneRowEarlyAndAGridAtTheFirstCellOfItsRow() throws {
        let column = try list("ScrollView { List(spacing: 0) { for n in range(100) key n { Rect().frame(width: 200, height: 20) } } }")
        XCTAssertEqual(column.row(before: 410), 20)
        XCTAssertEqual(column.row(before: 400), 19)
        XCTAssertEqual(column.row(before: -50), 0)
        let grid = try list("ScrollView { LazyGrid(columns: 4, spacing: 0) { for n in range(80) key n { Rect().frame(height: 20) } } }")
        XCTAssertEqual(LoomRowSearch.first(atOrAfter: 110, in: grid.rowOffsets), 24)
        XCTAssertEqual(grid.row(before: 110), 20)
        let sections = try list("ScrollView { LazyGrid(columns: 4, spacing: 0, rowSpacing: 0) { for n in range(12) key n { Rect().frame(height: 20).section(n == 2 || n == 8) } } }")
        XCTAssertEqual([10, 30, 50, 70, 90, 110].map { sections.row(before: $0) }, [0, 2, 3, 7, 8, 9])
    }

    func testTheFirstRowOnScreenIsTheOneThatHoldsTheScrollPosition() throws {
        let list = try list("ScrollView { List(spacing: 0) { for n in range(40) key n { Rect().frame(width: 200, height: n % 5 == 0 ? 0 : 20) } } }", without: [12])
        func shown(_ y: CGFloat, skipping skipped: Int = -1) -> Value? {
            LoomRowSearch.firstShown(in: list, from: y, height: 200) { row in
                let index = row.locals.last?.asInt ?? -1
                return index == skipped ? nil : .int(index)
            }?.key
        }
        XCTAssertEqual(shown(0), .int(1))
        XCTAssertEqual(LoomRowSearch.firstShown(in: list, from: 47, height: 200) { _ in .null }?.offset, 40)
        XCTAssertEqual(shown(59), .int(3))
        XCTAssertEqual(shown(59.5), .int(4))
        XCTAssertEqual(shown(80), .int(6))
        XCTAssertEqual(shown(47, skipping: 3), .int(4))
        XCTAssertEqual(shown(190), .int(13))
        XCTAssertNil(shown(-300))
        XCTAssertNil(shown(9000))
        let spaced = try self.list("ScrollView { List(spacing: 10) { for n in range(9) key n { Rect().frame(width: 200, height: n % 2 == 0 ? 20 : 0) } } }")
        XCTAssertEqual(LoomRowSearch.firstShown(in: spaced, from: 19.8, height: 200) { $0.locals.last }?.offset, 40, "a row without a height is not on screen")
    }
}
