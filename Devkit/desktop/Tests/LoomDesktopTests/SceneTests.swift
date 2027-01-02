@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class SceneTests: SceneTestCase {
    private func scene(_ nodes: String, _ arguments: String = "") -> String {
        "Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])\(arguments)) { \(nodes) }"
    }

    func testADocumentWithoutASceneKeepsNoScenes() throws {
        let screen = try open("Text(\"a\")")
        XCTAssertNil(screen.scenes)
    }

    func testTheTimeOfAShotOnlyMovesWithItsWaits() {
        let (ahead, screen) = (Desktop.ahead, Desktop.screen)
        defer {
            Shot.end()
            (Desktop.ahead, Desktop.screen) = (ahead, screen)
        }
        Desktop.screen = nil
        Shot.begin(drivesTimers: true)
        let start = Desktop.now(at: 4)
        XCTAssertEqual(Desktop.now(at: 9), start)
        Desktop.wait(0.25, at: 0)
        XCTAssertEqual(Desktop.now(at: 20), start + 0.25)
        XCTAssertEqual(Desktop.now(at: 30), start + 0.25)
        Shot.end()
        XCTAssertEqual(Desktop.now(at: 31), start + 31.25)
        XCTAssertEqual(Desktop.now(at: 32), start + 32.25)
    }

    func testHoverAsksForAFrameOnlyWhenTheNodeChanges() throws {
        let screen = try make("on hover3d(id, x, y, z) { emit(\"hover\", id) }\n" + scene("Mesh(.box).id(\"box\")") + ".frame(width: 200, height: 200)")
        for (x, asks) in [(20, true), (21, false), (100, true), (105, false), (30, true), (31, false)] {
            screen.frame(size, scale: 1, time: 0)
            screen.hover(CGPoint(x: x, y: 100), cause: .move)
            XCTAssertEqual(screen.awaitsFrame, asks, "\(x)")
        }
    }

    func testAnActionThatOnlyChangesTheSceneAsksForAFrame() throws {
        let screen = try open("import g3d\non turn() { g3d.setCamera([3, 0, 8], [0, 0, 0]) }\non rest() { }\n" + scene("Mesh(.box)") + ".frame(width: 200, height: 200)")
        let scenes = try XCTUnwrap(screen.scenes), before = try XCTUnwrap(scenes.picture(0)).pixels
        XCTAssertFalse(scenes.isRunning)
        var asked = 0
        screen.asksForFrame = { asked += 1 }
        XCTAssertTrue(screen.runtime.handle("rest"))
        XCTAssertEqual(asked, 0)
        XCTAssertTrue(screen.runtime.handle("turn"))
        XCTAssertEqual(asked, 1)
        screen.frame(size, scale: 1, time: 0.1)
        XCTAssertFalse(try XCTUnwrap(scenes.picture(0)).pixels == before)
    }

    func testKeysReachTheHandlerWithTheNamesOfLoomUI() throws {
        let screen = try open("on key(code, down) { emit(\"key\", code, down) }\n" + scene("Mesh(.box)") + ".frame(width: 200, height: 200)")
        XCTAssertTrue(screen.takes("left", modifiers: 0))
        XCTAssertTrue(screen.takes("left", modifiers: 32))
        XCTAssertTrue(screen.takes("enter", modifiers: 0))
        screen.edit(0, session: 0, range: nil, text: "W", selected: nil)
        XCTAssertEqual(events, ["key left true", "key return true", "key w true"])
    }

    func testKeysStayWithTheDocumentWhenNoSceneIsShown() throws {
        let box = scene("Mesh(.box)") + ".frame(width: 100, height: 100)"
        for source in ["if shown { \(box) }", box + ".hidden(!shown)"] {
            let screen = try open("state shown = false\non key(code, modifiers, repeated) { emit(\"got\", code, repeated) }\nVStack { \(source) }")
            XCTAssertTrue(screen.takes("left", modifiers: 32))
            screen.edit(0, session: 0, range: nil, text: "w", selected: nil)
            XCTAssertEqual(events, ["got left true"])
        }
    }

    func testALetterStaysOutOfTheSceneWhileAMenuIsOpen() throws {
        prepareDesktopText()
        let screen = try make("on key(code, down) { emit(\"key\", code) }\nVStack { " + scene("Mesh(.box)")
            + ".frame(width: 200, height: 100); Text(\"Hello\").size(40).selectable().frame(width: 200, height: 100) }")
        let word = CGPoint(x: 40, y: 150)
        _ = try pictureData(screen, steps: [.select(word, word, clicks: 2), .menu(word.x, word.y), .keyDown("w"), .key("escape"), .keyDown("e")])
        XCTAssertEqual(events, ["key e"])
    }

    func testAPassedKeyIsNotHeld() throws {
        let screen = try make("on key(code, down) { emit(\"key\", code) }\n" + scene("Mesh(.box)") + ".frame(width: 200, height: 200)")
        let record = screen.emitted
        screen.emitted = { [unowned screen] name, args in
            screen.passEvent()
            return record?(name, args) ?? false
        }
        screen.frame(size, scale: 1, time: 0)
        XCTAssertFalse(screen.takes("down", modifiers: 0))
        XCTAssertFalse(screen.takes("down", modifiers: 32))
        XCTAssertEqual(events, ["key down"])
    }

    func testAHeldLetterRunsTheHandlerOnce() throws {
        let screen = try open("on key(code, down) { emit(\"key\", code) }\n" + scene("Mesh(.box)") + ".frame(width: 200, height: 200)")
        screen.edit(0, session: 0, range: nil, text: "w", selected: nil)
        for _ in 0..<3 { screen.edit(Screen.repeatedText, session: 0, range: nil, text: "w", selected: nil) }
        screen.edit(Screen.repeatedText, session: 0, range: nil, text: "a", selected: nil)
        XCTAssertEqual(events, ["key w"])
    }
}
