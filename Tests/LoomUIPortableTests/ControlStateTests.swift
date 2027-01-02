import XCTest
@testable import LoomCore
@testable import LoomUI

final class ControlStateTests: XCTestCase {
    func testCubeReadsDirectionAndBoxAndClampsProgress() throws {
        let cube = try XCTUnwrap(LoomCubeState(.record([
            "direction": .string("left"), "progress": .double(1.2), "settle": .bool(true),
            "box": .list([.int(2), .int(3), .int(100), .int(80)])
        ])))
        XCTAssertEqual(cube.direction, -1)
        XCTAssertEqual(cube.box, CGRect(x: 2, y: 3, width: 100, height: 80))
        XCTAssertEqual(cube.progress, 1)
    }
}
