@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import XCTest

final class SceneTests: SceneTestCase {
    private func scene(_ nodes: String, _ arguments: String = "") -> String {
        "Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])\(arguments)) { \(nodes) }"
    }

    private func shot(_ body: String, _ steps: [String] = []) throws -> Data {
        let screen = try make("ZStack { \(body) }.frame(width: 200, height: 200)")
        return try pictureData(screen, ["--scale", "1"] + steps)
    }

    private func rect(_ color: String, _ side: Int) -> String { "Rect().fill(\"\(color)\").frame(width: \(side), height: \(side))" }

    private let whole = ".frame(width: 200, height: 200)"

    func testGlyphSurfacesUseTheHostFontInTheCapturedScene() throws {
        func glyphs(_ alphabet: String) throws -> Data {
            let box = "Mesh(.box).size(3).material(.glyphs(\"#ffffff\", alphabet: \"\(alphabet)\", scale: 5, fill: 0, grain: 0, cutout: 0.3))"
            return try shot(scene(box, ", background: \"#000000\"") + whole)
        }
        let marks = try glyphs("#")
        XCTAssertNotEqual(marks, try shot(rect("#000000", 200)))
        XCTAssertNotEqual(marks, try glyphs("+"))
        XCTAssertEqual(marks, try glyphs("#"))
    }

    func testTheSceneKeepsToItsClipAndOpacity() throws {
        let red = scene("Mesh(.box).size([20, 20, 1]).material(.unlit(\"#ff0000\"))") + ".frame(width: 100, height: 100)"
        for look in ["", ".cornerRadius(50).clip()", ".opacity(0.8)"] {
            XCTAssertEqual(try shot(rect("#ffffff", 200) + "; " + red + look), try shot(rect("#ffffff", 200) + "; " + rect("#ff0000", 100) + look), look)
        }
    }

    func testAViewBehindShowsThroughAClearBackground() throws {
        let red = scene("Mesh(.box).size(2).material(.unlit(\"#ff0000\"))") + whole
        XCTAssertEqual(try shot(rect("#00ff00", 200) + "; " + red), try shot(rect("#00ff00", 200) + "; " + rect("#ff0000", 100)))
    }

    func testTheHostMovesScenesWithoutTheScreen() throws {
        func half(_ motion: String) -> String { scene("Mesh(.box).material(.unlit(\"#ff0000\"))\(motion)", ", background: \"#000000\"") + ".frame(width: 100, height: 200)" }
        let scenes = "HStack(spacing: 0) { \(half(".move([1, 0, 0]).spin([0, 90, 45])")); \(half(".spin([0, 0, 90])")) }"
        for (look, count) in [("", 2), (".offset(y: 90)", 2), (".blur(3)", 0), (".mask { Rect().fill(\"#ffffff\").cornerRadius(40) }", 0)] {
            let pictures = try [false, true].map { isWhole in
                let screen = try open("ZStack { \(scenes)\(look) }.frame(width: 198, height: 198).clip()")
                return try paintedData(size) { scale in
                    GlassHost.capturing = isWhole
                    screen.frame(self.size, scale: scale, time: 0.02)
                    guard let handle = screen.hostedPage?.handle else { return XCTFail() }
                    let steps = 0..<loom_host_scene_count(handle), turn = screen.frameNumber
                    XCTAssertEqual(steps.count, isWhole ? 0 : count, look)
                    for time in [0.05, 0.1, 0.15] {
                        if steps.isEmpty { screen.frame(self.size, scale: scale, time: time) } else { steps.forEach { XCTAssertEqual(loom_host_scene_tick(handle, $0, time - 0.02), 1.0 / 60) } }
                    }
                    XCTAssertEqual(screen.frameNumber == turn, !steps.isEmpty, look)
                }
            }
            XCTAssertEqual(pictures[0], pictures[1], look)
        }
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
