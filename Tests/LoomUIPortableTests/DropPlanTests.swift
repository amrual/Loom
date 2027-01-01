import XCTest
import LoomCore
import LoomGeometry
@testable import LoomUI

final class DropPlanTests: XCTestCase {
    func testContentsKeepTheirFilesAndSetTheirKinds() {
        let modern = LoomDropContents(files: ["/tmp/a.png"], hasImage: true, text: "hello", board: "drag")
        XCTAssertEqual(modern.files, ["/tmp/a.png"])
        XCTAssertEqual(modern.text, "hello")
        XCTAssertEqual(modern.board, "drag")
        XCTAssertEqual(modern.kinds, DropKinds.files | DropKinds.image | DropKinds.text)

        let plain = LoomDropContents(files: ["/tmp/legacy.txt"], hasImage: false, text: nil, board: "drag")
        XCTAssertEqual(plain.files, ["/tmp/legacy.txt"])
        XCTAssertEqual(plain.text, "")
        XCTAssertEqual(plain.kinds, DropKinds.files)
    }
}
