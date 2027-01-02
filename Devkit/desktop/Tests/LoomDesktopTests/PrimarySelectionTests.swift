@testable import LoomRenderer
import XCTest

final class PrimarySelectionTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 300, height: 120) }
    private var offered: [String] = []

    override func setUp() {
        super.setUp()
        hold(Screen.offerSelection, { [unowned self] in offered.append($0) }) { Screen.offerSelection = $0 }
    }

    private func selectByKeys(_ body: String) throws {
        let screen = try open("state shown = \"alpha beta\"\nZStack(alignment: .topLeading) { \(body).id(\"field\") }")
        XCTAssertTrue(screen.focus(on: "field"), body)
        screen.type("hidden")
        screen.key("home", modifiers: 1)
        screen.key("a", modifiers: 16)
    }

    func testSecretTextIsNeverOffered() throws {
        for body in [
            "TextField(\"Password\", text: $shown).secure().frame(width: 300, height: 40)",
            "TextField(\"Password\").secretField(\"password\").frame(width: 300, height: 40)",
            "KeyEntry(text: shown, selection: [0, 5]).frame(width: 300, height: 40).onChange { emit(\"edit\", newValue) }",
        ] { try selectByKeys(body) }
        XCTAssertEqual(offered, [])
        try selectByKeys("TextField(\"Name\", text: $shown).frame(width: 300, height: 40)")
        XCTAssertFalse(offered.isEmpty)
    }
}
