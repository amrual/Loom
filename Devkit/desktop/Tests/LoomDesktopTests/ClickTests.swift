@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class ClickTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 200, height: 100) }
    override var holdsClock: Bool { true }
    private let point = CGPoint(x: 100, y: 50), beside = CGPoint(x: 5, y: 5)

    private func down(_ screen: Screen, _ p: CGPoint, clicks: Int = 1, modifiers: UInt32 = 0) { screen.down(p, button: 0, clicks: clicks, modifiers: modifiers) }
    private func up(_ screen: Screen, _ p: CGPoint, clicks: Int = 1, modifiers: UInt32 = 0) { screen.up(p, button: 0, clicks: clicks, modifiers: modifiers) }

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
