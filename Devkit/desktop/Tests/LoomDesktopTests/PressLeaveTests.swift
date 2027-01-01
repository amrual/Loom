@testable import LoomDesktop
@testable import LoomRenderer
import XCTest

final class PressLeaveTests: XCTestCase {
    private let size = CGSize(width: 200, height: 100), inside = CGPoint(x: 50, y: 50), outside = CGPoint(x: 150, y: 50)

    func testAPictureAfterAClickDoesNotCatchTheFade() throws {
        func shot(_ steps: [String]) throws -> Data {
            return try pictureData("Rect().fill(\"#FF0000\").fillWidth().fillHeight().onTap {}", size, steps)
        }
        XCTAssertEqual(try shot(["--click", "50,50"]), try shot([]))
    }
}
