@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class PagerTests: ScreenTestCase {
    func testAReopenedSessionDoesNotUseThePreviousPagesFrames() throws {
        let size = CGSize(width: 200, height: 140)
        let screen = try open("state selected = 1\nPager(selection: $selected) { Rect(); Rect() }", size: size)
        screen.frame(size, scale: 1, time: 0)
        let old = try XCTUnwrap(screen.hostedPage)
        let handle = try XCTUnwrap(old.handle)
        screen.runtime.trust = screen.runtime.trust == .app ? .user : .app
        XCTAssertNil(old.handle)
        screen.frame(size, scale: 1, time: 1)
        XCTAssertTrue(screen.drawsRustPage)
        XCTAssertNotEqual(try XCTUnwrap(screen.hostedPage?.handle), handle)
        XCTAssertEqual(screen.runtime.root.selectedPage, 1)
    }
}
