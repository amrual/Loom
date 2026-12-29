import Foundation
import LoomCompiler
@testable import LoomCore
import XCTest

final class ReorderDragTests: XCTestCase {
    func testVoiceOverOffersOnlyTheMovesThatStayInRange() {
        XCTAssertEqual(ReorderMove.available(from: 1, in: 0...2), [.back, .forward])
        XCTAssertEqual(ReorderMove.available(from: 0, in: 0...2), [.forward])
        XCTAssertEqual(ReorderMove.available(from: 2, in: 0...2), [.back])
        XCTAssertEqual(ReorderMove.available(from: 0, in: 0...0), [])
        XCTAssertEqual(ReorderMove.back.title(horizontal: false).fallback, "Move Up")
        XCTAssertEqual(ReorderMove.forward.title(horizontal: true).key, "VoiceOver.Common.MoveLater")
    }

    func testVoiceOverUsesLocalizedMoveNamesAndFallsBackOnlyForMissingKeys() {
        let strip = ReorderMove.actions(from: 2, in: 1...3, horizontal: true) { key in
            key == "VoiceOver.Common.MoveEarlier" ? "Früher" : key
        }
        XCTAssertEqual(strip.map(\.name), ["Früher", "Move Later"])
        XCTAssertEqual(strip.map(\.offset), [-1, 1])
        let list = ReorderMove.actions(from: 2, in: 1...3, horizontal: false) { key in
            key == "VoiceOver.Common.MoveUp" ? nil : ""
        }
        XCTAssertEqual(list.map(\.name), ["Move Up", ""])
    }

    func testVoiceOverRechecksTheCurrentRowAndRangeWhenInvoked() {
        let offered = ReorderMove.actions(from: 4, in: 4...6, horizontal: false) { _ in nil }
        XCTAssertEqual(offered.map(\.name), ["Move Down"])
        guard let action = offered.first else { return }
        XCTAssertEqual(ReorderMove.destination(from: 5, by: action.offset, in: 4...6), 6)
        XCTAssertNil(ReorderMove.destination(from: 5, by: action.offset, in: 4...5))
        XCTAssertNil(ReorderMove.destination(from: 6, by: action.offset, in: 4...6))
    }

    func testTheMovableRangeStopsAtItsReach() throws {
        let runtime = try loomRuntime("""
        VStack { for row in range(8) key row { Text(str(row)).moveDisabled(row == 6) }.onMove { emit("move", from, to) } }
        """)
        let rows = try XCTUnwrap(runtime.root.children.first)
        XCTAssertEqual(rows.movableRange(around: 3), 0...5)
        XCTAssertEqual(rows.movableRange(around: 3, reach: 1), 2...4)
        XCTAssertEqual(rows.movableRange(around: 5, reach: 1), 4...5)
        XCTAssertNil(rows.movableRange(around: 6, reach: 1))
    }
}
