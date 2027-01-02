@testable import LoomDesktop
@testable import LoomRenderer
import LoomCore
import XCTest

final class CopyMenuTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 400, height: 100) }
    override func setUp() { prepareDesktopText() }

    func testNoMenuOpensBesideAClosedSpoiler() throws {
        let screen = try open("Text(spans: [[\"text\": \"one\\n\"], [\"text\": \"hidden\", \"spoiler\": true]]).onLink { }.font(size: 13).lineHeight(points: 40)")
        let text = try XCTUnwrap(screen.runtime.root), x = 10.0
        func pointed(_ y: CGFloat) -> PointedText? { screen.hostedPage?.text(text, at: CGPoint(x: x, y: y)) }
        let above = try XCTUnwrap(stride(from: 1.0, to: 39.0, by: 0.25).first { pointed($0)?.touchesSpoiler == true })
        XCTAssertEqual(pointed(above)?.isConcealed, false)
        XCTAssertFalse(screen.menu(CGPoint(x: x, y: above)))
        XCTAssertNil(screen.openMenu)
        XCTAssertTrue(screen.menu(CGPoint(x: x, y: above - 0.25)))
        XCTAssertNotNil(screen.openMenu)
    }
}
