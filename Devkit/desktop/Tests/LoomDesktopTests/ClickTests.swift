@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class ClickTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 200, height: 100) }
    override var holdsClock: Bool { true }
    private let point = CGPoint(x: 100, y: 50), beside = CGPoint(x: 5, y: 5)


    private let button = "Rect().fill(\"#336699\").frame(width: 200, height: 100).onTap { emit(\"button\") }"

    private func covering(_ control: String, _ cover: String) throws -> Screen {
        prepareDesktopText()
        return try open("state text = \"\"\nZStack { \(control).frame(width: 200, height: 100)\n\(cover) }")
    }

    func testARightClickAboveNativesDoesNotOpenTheMenuOfTheFieldUnderIt() throws {
        for (cover, opens) in [(button, true), (button + ".aboveNatives()", false)] {
            let screen = try covering("SearchField(\"Find\")", cover)
            screen.click(point, button: 1)
            XCTAssertEqual(screen.painter.menu != nil, opens, cover)
            XCTAssertEqual(screen.typing != nil, opens, cover)
        }
    }
}
