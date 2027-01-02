@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class PaddedViewTests: XCTestCase {
    private let size = CGSize(width: 260, height: 400)

    private func screen(_ view: String, rightToLeft: Bool) throws -> Screen {
        try Screen(document: LoomCompiler.compile("""
        state amount = 25
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 260, height: 400).onTap { emit("back") }
            \(view)
        }
        """), title: "", size: size, state: [:], rightToLeft: rightToLeft)
    }

    private func open(_ view: String, rightToLeft: Bool = false) throws -> Screen {
        let screen = try screen(view, rightToLeft: rightToLeft)
        screen.frame(size, scale: 1, time: 0)
        return screen
    }

    func testTheMenuKeyOpensTheMenuInTheMiddleOfAPaddedControl() throws {
        let screen = try open("Toggle(value: true).frame(width: 84, height: 24).padding(leading: 40).onTap {}.onMenu { emit(\"menu\", x, y, rootX, rootY) }.id(\"switch\")")
        var events: [String] = []
        screen.hear { name, args in events.append(([name] + args.map(\.text)).joined(separator: " ")) }
        screen.focusControl(try XCTUnwrap(screen.element(withId: "switch")))
        screen.openFocusedMenu()
        XCTAssertEqual(events, ["menu 62 12 62 12"])
    }
}
