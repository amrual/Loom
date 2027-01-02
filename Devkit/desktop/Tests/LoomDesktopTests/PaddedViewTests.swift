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

    func testAScreenReaderScrollsToTheSegmentItReads() throws {
        let screen = try open("ScrollView(.horizontal) { Segments(titles: [\"One\", \"Two\"], selected: 0).frame(width: 600, height: 40).padding(leading: 200) }.frame(width: 260, height: 40).id(\"scroll\")")
        let scroll = try XCTUnwrap(screen.element(withId: "scroll")), node = try XCTUnwrap(screen.accessNodes().first { $0.label == "Two" })
        screen.perform(node, .reveal, value: .nan, text: "")
        XCTAssertEqual(scroll.scrollOffset.x, 337, accuracy: 0.001)
    }

    func testTheMenuKeyOpensTheMenuInTheMiddleOfAPaddedControl() throws {
        let screen = try open("Toggle(value: true).frame(width: 84, height: 24).padding(leading: 40).onTap {}.onMenu { emit(\"menu\", x, y, rootX, rootY) }.id(\"switch\")")
        var events: [String] = []
        screen.hear { name, args in events.append(([name] + args.map(\.text)).joined(separator: " ")) }
        screen.focusControl(try XCTUnwrap(screen.element(withId: "switch")))
        screen.key("menu", modifiers: 0)
        XCTAssertEqual(events, ["menu 62 12 62 12"])
    }
}
