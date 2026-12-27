import XCTest
import LoomCompiler
import LoomCore
@testable import LoomUI

final class PortableThemeFontTests: XCTestCase {
    func testANewThemeFontIsMeasuredAgainInAView() throws {
        let view = LoomView(document: try LoomCompiler.compile("""
        import text
        VStack(alignment: .leading, spacing: 0) {
            Rectangle().frame(width: text.measure("Chats", ["style": "body"])[0], height: 10).id("title")
        }
        """), theme: .light, frame: CGRect(x: 0, y: 0, width: 300, height: 100), trust: .app)
        view.updateNow()
        let before = view.rect(of: try XCTUnwrap(view.element(id: "title"))).width
        view.theme = LoomTheme(colors: [:], fontSizes: ["body": (30, "regular")], isDark: false)
        view.updateNow()
        XCTAssertGreaterThan(view.rect(of: try XCTUnwrap(view.element(id: "title"))).width, before * 1.5)
    }
}
