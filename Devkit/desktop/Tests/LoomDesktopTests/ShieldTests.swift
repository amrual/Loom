@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class ShieldTests: ScreenTestCase {
    func testOnlyAProtectedViewRaisesTheShield() throws {
        XCTAssertTrue(try open("Rect().fill(.red).frame(width: 40, height: 40).preventsCapture()").showsGuarded)
        XCTAssertFalse(try open("Rect().fill(.red).frame(width: 40, height: 40).preventsCapture(false)").showsGuarded)
        for (turn, shown) in [("", false), (".rotation3D(60, axis: \"y\", perspective: 120)", true)] {
            XCTAssertEqual(try open("Rect().fill(.red).frame(width: 200, height: 100).offset(x: 230)\(turn).preventsCapture()").showsGuarded, shown)
        }
        XCTAssertFalse(try open("Rect().fill(.red).frame(width: 40, height: 40)").showsGuarded)
    }

    func testAProtectedViewOfAnEmbeddedDocumentCounts() throws {
        let child = try open("Rect().fill(.red).frame(width: 40, height: 40).preventsCapture()")
        let screen = try make("Media(\"child\").frame(width: 100, height: 100)")
        screen.embedded = { $0 == "child" ? child : nil }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertTrue(screen.showsGuarded)
        screen.embedded = { _ in nil }
        screen.frame(size, scale: 1, time: 1)
        XCTAssertFalse(screen.showsGuarded)
    }

    func testALedPageIsAskedAgainWhenItBecomesSecret() throws {
        let screen = try open("Rect().fill(.red).frame(width: 40, height: 40)"), window = TestRenderWindow()
        window.screen = screen
        window.perform {
            XCTAssertNotNil(screen.leadPage())
            for isSecret in [true, false] {
                XCTAssertEqual(windowAnswer(screen, size, 1).map { $0 & 2 }, isSecret ? 0 : 2)
                window.redraws = 0
                screen.isSecret = isSecret
                XCTAssertEqual(window.redraws, 1)
                screen.isSecret = isSecret
                XCTAssertEqual(window.redraws, 1, "the same answer asks for nothing")
            }
            XCTAssertEqual(windowAnswer(screen, size, 2).map { $0 & 2 }, 0)
        }
    }
}
