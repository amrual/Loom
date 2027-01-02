#if DEBUG
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class WindowWheelTests: XCTestCase {
    private let size = CGSize(width: 300, height: 400)

    func testTheWheelTellsARustPageTheTimeOfItsPictures() throws {
        let screen = try Screen(document: LoomCompiler.compile("Rect()"), title: "", size: size, state: [:])
        var times: [Double] = []
        _ = try film(screen, size, 1, steps: 3) { _ in
            XCTAssertTrue(screen.drawsRustPage)
            times.append(screen.rustPageNow * 60)
        }
        XCTAssertEqual(times.map { $0.rounded() }, [1, 2, 3])
    }
}
#endif
