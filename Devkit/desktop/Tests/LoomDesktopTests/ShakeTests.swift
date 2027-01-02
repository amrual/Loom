import Foundation
import LoomCore
import XCTest
@testable import LoomDesktop
@testable import LoomRenderer

final class ShakeTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 400, height: 200) }
    private var beeps = 0

    override func setUp() {
        super.setUp()
        beeps = 0
        hold(Screen.beep, { [weak self] in self?.beeps += 1 }) { Screen.beep = $0 }
    }

    private func open(_ source: String) throws -> Screen {
        let folder = try temporaryFolder()
        let library = #"""
        [{"name":"ui","summary":"","functions":[{"name":"shake","summary":"","kind":"action","access":"user","parameters":["id","silent"],"parameterTypes":["string","bool"],"optional":1},{"name":"shakeWhole","summary":"","kind":"action","access":"user","parameters":["id"],"parameterTypes":["string"],"optional":0}]}]
        """#
        for (name, text) in ["screen.loom": "import ui\n" + source, "prelude.loom": "", "TelegramLibraries.json": library] {
            try Data(text.utf8).write(to: folder.appendingPathComponent(name))
        }
        let screen = try Screen(Options([folder.appendingPathComponent("screen.loom").path, "--prelude", folder.appendingPathComponent("prelude.loom").path]))
        screen.frame(size, scale: 1, time: 0)
        return screen
    }

    func testAWrongKeyOfACodeBeepsAndReturnDoesNot() throws {
        let screen = try open("""
        state code = "12"
        VStack { CodeField(count: 4, code: $code).id("code").onTap { code = "" } }
        """)
        XCTAssertTrue(screen.focus(on: "code"))
        screen.key("left", modifiers: 0)
        screen.edit(0, session: try XCTUnwrap(screen.typing?.session), range: nil, text: "x", selected: nil)
        XCTAssertEqual(beeps, 1)
        screen.key("enter", modifiers: 0)
        XCTAssertEqual(beeps, 1)
    }

    func testTheTextOfARejectedFieldGivesWayToTheNextTry() throws {
        let screen = try open("""
        VStack(spacing: 0) {
            TextField("New").secretField("new")
            TextField("Again").secretField("again")
            TextField("Closed").secretField("closed").disabled(true)
            TextField("Name").id("name")
        }
        """)
        func shake(_ ids: String..., silent: Bool = false) -> Range<Int>? {
            for id in ids { screen.wantShake(id, whole: false, silent: silent) }
            screen.frame(size, scale: 1, time: 1)
            return screen.typing?.edit.selection
        }
        ["new", "again", "name"].forEach { screen.setText($0, "9999") }
        XCTAssertNil(shake("new", silent: true))
        XCTAssertNil(shake("name"))
        for (first, last) in [("new", "again"), ("again", "new")] {
            let selection = shake(first, last)
            XCTAssertEqual(screen.rustFieldElement?.style.secretField, last)
            XCTAssertEqual(selection, 0..<4)
        }
        XCTAssertTrue(screen.focus(on: "name"))
        XCTAssertEqual(shake("name", silent: true), 4..<4)
        XCTAssertEqual(shake("closed", "name"), 0..<4)
        beeps = 0
        XCTAssertEqual(shake("name", "name"), 0..<4)
        XCTAssertEqual(beeps, 1)
    }
}
