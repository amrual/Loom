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
}
