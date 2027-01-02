@testable import LoomDesktop
@_spi(LoomDesktop) @testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomUI
import XCTest

final class HeldKeysTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 320, height: 240) }
    private var folder = URL(fileURLWithPath: NSTemporaryDirectory())

    private static let platformer = """
    Physics(gravity: [0, 1500], bounds: false) {
        Rect().fill("#3a7d44").frame(width: 320, height: 40).offset(x: 0, y: 200).body(.static)
        Rect().fill("#e5484d").frame(width: 20, height: 40).offset(x: 20, y: 160).body(.platformer, speed: 100).id("hero")
    }.frame(width: 320, height: 240)
    """
    private static let report = "on key(code, down) { emit(\"key\", code, down) }\n"
    private static let scene = "Scene3D(camera: .ortho(size: 4, position: [0, 0, 10], target: [0, 0, 0])) { Mesh(.box) }.frame(width: 320, height: 160)"

    override func setUpWithError() throws {
        folder = try temporaryFolder()
    }

    override func tearDown() {
        Desktop.endDocuments()
    }

    #if LOOM_CAPTURE
    private func shoot(_ source: String, _ steps: [String]) throws -> [UInt8] {
        let picture = folder.appendingPathComponent("picture.png")
        XCTAssertTrue(try runLed(make(source), Options(["game.loom"] + steps + ["--scale", "1", "--shot", picture.path])))
        let id = loom_image_open(picture.path)
        defer { loom_image_close(id) }
        var bytes = [UInt8](repeating: 0, count: Int(size.width * size.height) * 4)
        XCTAssertTrue(loom_image_copy(id, &bytes, bytes.count))
        return bytes
    }

    func testAShotHoldsKeysAcrossItsSteps() throws {
        _ = try shoot(Self.report + Self.scene, ["--key", "left", "--type", "a", "--key-down", "shift+w", "--key-down", "up", "--key-up", "w"])
        XCTAssertEqual(take(), ["key left true", "key left false", "key a true", "key a false", "key w true", "key up true", "key w false"])
        func walked(_ steps: String...) throws -> Int {
            let bytes = try shoot(Self.platformer, steps), row = 180 * Int(size.width) * 4
            return try XCTUnwrap((0 ..< Int(size.width)).first { bytes[row + $0 * 4 + 2] > 200 && bytes[row + $0 * 4 + 1] < 100 }) - 20
        }
        XCTAssertEqual(try walked("--wait", "1"), 0)
        let released = try walked("--key-down", "right", "--wait", "0.5", "--key-up", "right", "--wait", "2")
        XCTAssertGreaterThan(released, 40)
        XCTAssertGreaterThan(try walked("--key-down", "right", "--wait", "1"), released + 10)
    }

    func testAWaitWithARunningGameMovesTheClockByItsSeconds() throws {
        DesktopStage.install()
        prepareDesktopText()
        hold(Desktop.ahead, Desktop.ahead) { Desktop.ahead = $0 }
        defer { Desktop.leaveStage() }
        let source = "state late = false\n" + Self.platformer + ".onAppear { after(3) { late = true } }"
        for (waits, fired) in [(["--wait", "2"], false), (["--wait", "2", "--wait", "2"], true)] {
            let window = LoomViewWindow(size: size)
            let view = try LoomView(document: LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
            window.root.addSubview(view)
            let stage = try DesktopStage(window, title: "Game")
            stage.show()
            XCTAssertTrue(try Desktop.run(stage.screen, Options(["game.loom"] + waits + ["--shot", folder.appendingPathComponent("wait.png").path])))
            XCTAssertEqual(view.runtime.value(of: "late"), Value.bool(fired), "\(waits)")
        }
    }
    #endif
}
