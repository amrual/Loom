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

    private func click(_ screen: Screen, _ x: Double, _ y: Double, button: UInt32 = 0) -> [String] {
        var events: [String] = []
        screen.hear { name, args in events.append(([name] + args.map(\.text)).joined(separator: " ")) }
        screen.click(CGPoint(x: x, y: y), button: button)
        return events
    }

    private func assertFrame(_ frame: CGRect, _ expected: CGRect, _ message: String, line: UInt = #line) {
        XCTAssertEqual(frame.minX, expected.minX, accuracy: 0.001, message, line: line)
        XCTAssertEqual(frame.minY, expected.minY, accuracy: 0.001, message, line: line)
        XCTAssertEqual(frame.width, expected.width, accuracy: 0.001, message, line: line)
        XCTAssertEqual(frame.height, expected.height, accuracy: 0.001, message, line: line)
    }

    func testTurnedSegmentsArePickedWhereTheyAreDrawn() throws {
        let screen = try open("""
        Segments(titles: ["One", "Two"], selected: -1).frame(width: 240, height: 40).padding(leading: 80).rotation(180)
            .onChange { emit("pick", newValue) }.onMenu { emit("menu", segment) }
        """)
        let nodes = screen.accessNodes().filter { $0.role == .radioButton }
        XCTAssertEqual(nodes.map(\.label), ["One", "Two"])
        assertFrame(nodes[0].frame, CGRect(x: 160, y: 3, width: 77, height: 34), "One")
        assertFrame(nodes[1].frame, CGRect(x: 83, y: 3, width: 77, height: 34), "Two")
        XCTAssertEqual(click(screen, 170, 20), ["pick 0"])
        XCTAssertEqual(click(screen, 150, 20), ["pick 1"])
        XCTAssertEqual(click(screen, 170, 20, button: 1), ["menu 0"])
        XCTAssertEqual(click(screen, 150, 20, button: 1), ["menu 1"])
        var events: [String] = []
        screen.hear { name, args in events.append(([name] + args.map(\.text)).joined(separator: " ")) }
        for node in nodes {
            screen.perform(node, .press, value: .nan, text: "")
            screen.perform(node, .menu, value: .nan, text: "")
        }
        XCTAssertEqual(events, ["pick 0", "menu 0", "pick 1", "menu 1"])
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
        screen.openFocusedMenu()
        XCTAssertEqual(events, ["menu 62 12 62 12"])
    }
}
