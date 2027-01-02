@testable import LoomDesktop
@_spi(LoomDesktop) @testable import LoomRenderer
import LoomCompiler
import LoomCore

final class KeyTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 200, height: 100) }

    override func tearDown() { (Desktop.screen, Desktop.leave) = (nil, nil) }

    private func show(_ screen: Screen, embedding children: [String: Screen]) -> Screen {
        screen.hear { name, args in self.events.append(([name] + args.map(\.text)).joined(separator: " ")) }
        screen.frame(size, scale: 1, time: 0)
        Desktop.screen = screen
        if !children.isEmpty {
            screen.embedded = { children[$0] }
            screen.frame(size, scale: 1, time: 0)
        }
        return screen
    }

    private func openWithPass(_ source: String, embedding children: [String: Screen] = [:]) throws -> Screen {
        let folder = try temporaryFolder()
        let library = #"""
        [{"name":"ui","summary":"","functions":[{"name":"pass","summary":"","kind":"action","access":"user"}, {"name":"unfocus","summary":"","kind":"action","access":"user"},
        {"name":"focus","summary":"","kind":"action","access":"user","parameters":["id","selectAll"],"parameterTypes":["string","bool"],"optional":1}]}]
        """#
        for (name, text) in ["screen.loom": "import ui\n" + source, "prelude.loom": "", "TelegramLibraries.json": library] {
            try Data(text.utf8).write(to: folder.appendingPathComponent(name))
        }
        return show(try Screen(Options([folder.appendingPathComponent("screen.loom").path, "--prelude", folder.appendingPathComponent("prelude.loom").path])), embedding: children)
    }

    private func press(_ name: String, modifiers: UInt32 = 0) throws -> [String] {
        events = []
        key(0, UInt32(try XCTUnwrap(Screen.keys.firstIndex(of: name), name)), modifiers)
        return events
    }

    func testEscapeReachesTheDocumentThenTheHostAndLeavesTheAppWhenNothingTakesIt() throws {
        _ = try openWithPass("""
        state open = true
        on key(name) { if name == "escape" && open { open = false; emit("closed") } else { ui.pass() } }
        Rect().frame(width: 200, height: 100)
        """)
        Desktop.leave = { self.events.append("leave") }
        XCTAssertEqual(try press("escape"), ["closed"])
        XCTAssertEqual(try press("left") + press("escape"), ["leave"])
    }

    func testShiftEnterAddsALineToASecretFieldUnlessItIsAPassword() throws {
        let picture = try temporaryFolder().appendingPathComponent("picture.png")
        for (secure, expected) in [(false, [[], ["\n"]]), (true, [[""], ["", ""]])] {
            for (keys, sent) in zip([["shift+enter"], ["shift+enter", "enter"]], expected) {
                let screen = try make("""
                VStack { TextField("Note").secretField("note").secure(\(secure)).lineLimit(4).id("note") }
                """)
                var submissions: [String] = []
                screen.submitted = { _, value in submissions.append(value) }
                XCTAssertTrue(try runLed(screen, Options(["note.loom", "--tap", "note"] + keys.flatMap { ["--key", $0] } + ["--shot", picture.path])))
                XCTAssertEqual(submissions, sent, "\(secure) \(keys)")
            }
        }
    }
}
