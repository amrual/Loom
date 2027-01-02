@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class TimePickerTests: XCTestCase {
    private let size = CGSize(width: 200, height: 60)

    private func singlePicker() throws -> Screen {
        try Screen(document: LoomCompiler.compile("TimePicker(time: [\"hours\": 9, \"minutes\": 5]).frame(width: 200, height: 40)"), title: "", size: size, state: [:])
    }

    private func draw(_ screen: Screen) { screen.frame(size, scale: 1, time: 0) }

    private func picker(_ screen: Screen) throws -> Element { try XCTUnwrap(screen.hit(CGPoint(x: 119, y: 29)) { $0.kind == .timePicker }?.element) }

    private func hoursFrame(_ screen: Screen) throws -> CGRect { try XCTUnwrap(screen.accessNodes().first { $0.part == 1 }?.frame) }

    func testTabWrapsFromMinutesToHoursWhenThePickerIsTheOnlyStop() throws {
        let screen = try singlePicker()
        draw(screen)
        screen.focusControl(try picker(screen))
        screen.key("tab", modifiers: 0)
        XCTAssertEqual(screen.accessNodes().first(where: \.focused)?.part, 2)
        screen.key("tab", modifiers: 0)
        XCTAssertEqual(screen.accessNodes().first(where: \.focused)?.part, 1)
    }

    func testAScreenReaderFocusesEitherPart() throws {
        let screen = try singlePicker()
        draw(screen)
        for part: UInt32 in [2, 1, 2] {
            let node = try XCTUnwrap(screen.accessNodes().first { $0.part == part })
            screen.perform(node, .focus, value: .nan, text: "")
            draw(screen)
            XCTAssertEqual(screen.accessNodes().first(where: \.focused)?.part, part)
        }
    }

    func testAPickerThatTakesNoFocusLeavesTheKeyboardToTheOuterField() throws {
        let size = CGSize(width: 200, height: 80)
        for (modifier, kept) in [(".takesFocus(false)", true), ("", false)] {
            let window = try Screen(document: LoomCompiler.compile("""
            VStack(spacing: 0) {
                TextField("Search").fillWidth().frame(height: 40).id("search")
                Media("screen:child").fillWidth().frame(height: 40)\(modifier)
            }
            """), title: "", size: size, state: [:])
            let child = try singlePicker()
            window.embedded = { $0 == "screen:child" ? child : nil }
            window.frame(size, scale: 1, time: 0)
            let hours = try hoursFrame(child)
            for point in [CGPoint(x: 100, y: 20), CGPoint(x: hours.midX, y: hours.midY + 40)] {
                window.click(point)
            }
            XCTAssertEqual(child.editing, !kept, modifier)
            window.type("7")
            XCTAssertEqual(window.text("search"), kept ? "7" : "", modifier)
        }
    }
}
