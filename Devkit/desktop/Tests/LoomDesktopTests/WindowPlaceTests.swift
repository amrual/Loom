import LoomCompiler
import LoomCore
import XCTest
@testable import LoomDesktop
@testable import LoomRenderer

final class WindowPlaceTests: DocumentsCase {
    private var asked: [Bool?] = []

    override func setUp() {
        hold(Desktop.turnFullScreen, { [weak self] in self?.asked.append($0) }) { Desktop.turnFullScreen = $0 }
    }

    func testAWindowThatIsNotOpenLeavesTheOthersAlone() {
        HostWindow(id: 77).setFullScreen(true)
        XCTAssertEqual(asked, [])
        Desktop.main.setFullScreen(true)
        XCTAssertEqual(asked, [true])
    }
}
