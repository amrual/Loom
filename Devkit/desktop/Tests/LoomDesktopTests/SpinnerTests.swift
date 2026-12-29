@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomGeometry
import XCTest

final class SpinnerTests: XCTestCase {
    func testSpinnerUsesForegroundThenTintWithNoAccentFallback() throws {
        func spinner(_ source: String) throws -> Element {
            let runtime = LoomTestPage(document: try LoomCompiler.compile(source))
            var found: Element?
            runtime.root.forEachDescendant { if $0.kind == .spinner { found = $0 } }
            return try XCTUnwrap(found)
        }
        XCTAssertNil(DesktopSpinner.colorRef(try spinner("VStack { Spinner() }")))
        XCTAssertEqual(DesktopSpinner.colorRef(try spinner("VStack { Spinner().color(.red) }")), .token("red"))
        XCTAssertEqual(DesktopSpinner.colorRef(try spinner("VStack { Spinner().tint(.red) }")), .token("red"))
    }

    private func wake(_ source: String) throws -> Double? {
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: CGSize(width: 100, height: 100), state: [:])
        screen.frame(CGSize(width: 100, height: 100), scale: 1, time: 0.025)
        return screen.painter.wake
    }

    func testTheHostTurnsAVisibleSpinnerWithoutTheScreen() throws {
        XCTAssertNil(try wake("Spinner().frame(width: 20, height: 20)"))
    }

    func testASpinnerThatIsPartOfAPictureSchedulesTwentyFiveFramesPerSecond() throws {
        XCTAssertEqual(try XCTUnwrap(try wake("Spinner().frame(width: 20, height: 20).blur(3)")), 0.015, accuracy: 0.0001)
    }
}
