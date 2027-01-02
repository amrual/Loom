import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class LazyRowWindowTests: XCTestCase {
    private var session: LoomLayoutSession!

    private func list(_ source: String, without removed: [Int] = []) throws -> Element {
        session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroTextMeasurer(), visibleRowsOnly: true)
        _ = session.layout(in: CGSize(width: 200, height: 2400))
        let list = try XCTUnwrap(session.runtime.lazyForEaches.first)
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

    func testTheSearchFindsTheFirstCellOfAGridRow() throws {
        let grid = try list("ScrollView { LazyGrid(columns: 4, spacing: 0) { for n in range(80) key n { Rect().frame(height: 20) } } }")
        XCTAssertEqual(LoomRowSearch.first(atOrAfter: 110, in: grid.rowOffsets), 24)
    }

    func testTheFirstRowOnScreenIsTheOneThatHoldsTheScrollPosition() throws {
        let list = try list("ScrollView { List(spacing: 0) { for n in range(40) key n { Rect().frame(width: 200, height: n % 5 == 0 ? 0 : 20) } } }", without: [12])
        func shown(_ y: CGFloat, skipping skipped: Int = -1) -> Value? {
            LoomRowSearch.firstShown(in: list, from: y, height: 200) { row in
                let index = self.session.runtime.rowKey(of: row)?.asInt ?? -1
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
        XCTAssertEqual(LoomRowSearch.firstShown(in: spaced, from: 19.8, height: 200) { self.session.runtime.rowKey(of: $0) }?.offset, 40, "a row without a height is not on screen")
    }
}
