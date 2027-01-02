@testable import LoomUI
import XCTest

final class MenuPointerTests: XCTestCase {
    func testOpeningPressUsesOnlyTheFrontmostContainingLevel() throws {
        var checkedLevels: [Int] = []
        var checkedRows: [Int] = []
        func target(dragged: Bool, frontRow: Int?) -> (Int, Int)? {
            LoomMenuPointer.openingPressTarget(dragged: dragged, levels: [0, 1, 2], contains: { level in
                checkedLevels.append(level)
                return level != 2
            }, row: { level in
                checkedRows.append(level)
                return level == 1 ? frontRow : 4
            })
        }
        XCTAssertNil(target(dragged: false, frontRow: 3))
        XCTAssertTrue(checkedLevels.isEmpty)
        XCTAssertTrue(checkedRows.isEmpty)
        XCTAssertNil(target(dragged: true, frontRow: nil))
        XCTAssertEqual(checkedLevels, [2, 1])
        XCTAssertEqual(checkedRows, [1])
        let (level, row) = try XCTUnwrap(target(dragged: true, frontRow: 3))
        XCTAssertEqual(level, 1)
        XCTAssertEqual(row, 3)
        XCTAssertNil(LoomMenuPointer.openingPressTarget(dragged: true, levels: [0, 1], contains: { _ in false }, row: { _ in
            XCTFail("Row lookup ran outside every menu level")
            return nil
        }))
    }
}
