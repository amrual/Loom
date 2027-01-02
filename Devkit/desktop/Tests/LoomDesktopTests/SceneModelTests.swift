import Loom3D
import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
import LoomUI
import XCTest

final class SceneModelTests: XCTestCase {
    private final class Models: LoomModelAssetSource {
        let modelAssetScope = UUID().uuidString
        let payload = DemoCharacter3D.payload()

        func modelPayloadData(named name: String) -> Data? {
            name == "hero.glb" ? payload : nil
        }
    }

    private let size = CGSize(width: 96, height: 96)

    private func scene(_ model: String, handlers: String = "") throws -> URL {
        let folder = try temporaryFolder()
        let file = folder.appendingPathComponent("scene.loom")
        try """
        \(handlers)
        Scene3D(camera: .ortho(size: 4, position: [0, 1.5, 10], target: [0, 1.5, 0]), background: "#00000000", shadows: false) {
            Light(.ambient, intensity: 1)
            \(model)
        }.frame(width: 96, height: 96)
        """.write(to: file, atomically: true, encoding: .utf8)
        return file
    }

    func testRustPageDrawsTheProvidedModel() throws {
        let file = try scene(#"Model("hero.glb")"#)
        var options = try Options([file.path])
        options.models = Models()
        let screen = try Screen(options)
        let picture = try XCTUnwrap(TestPNG.decode(film(screen, size, 1, steps: 3) { _ in }))
        XCTAssertTrue(screen.drawsRustPage)
        XCTAssertNotEqual(Array(picture.rgba[((54 * picture.width + 48) * 4)...].prefix(4)), Array(picture.rgba.prefix(4)))
    }

    func testAHandlerInspectsAndSeeksAModelThenRestartsItsClock() throws {
        let file = try scene(#"Model("hero.glb").id("hero")"#, handlers: """
        import g3d
        state clips = []
        state joints = []
        state hips = []
        on preview() {
            g3d.play("hero", "jump", false, 0, 0)
            g3d.setTime("hero", 0.375)
            clips = g3d.clips("hero")
            joints = g3d.joints("hero")
            hips = g3d.jointPosition("hero", "hips")
        }
        on resume() { g3d.setSpeed("hero", 1) }
        on freeze() { g3d.stop("hero") }
        """)
        var options = try Options([file.path])
        options.models = Models()
        let screen = try Screen(options)
        screen.clock.uptime = { 0 }
        screen.frame(size, scale: 1, time: 0)
        let scenes = try XCTUnwrap(screen.scenes)
        let standing = try XCTUnwrap(scenes.picture(0)).pixels
        XCTAssertFalse(scenes.isRunning)
        XCTAssertTrue(screen.runtime.handle("preview"))
        screen.frame(size, scale: 1, time: 0)
        XCTAssertTrue(screen.runtime.value(of: "clips")?.asList?.contains("jump") == true)
        XCTAssertTrue(screen.runtime.value(of: "joints")?.asList?.contains("rightHand") == true)
        XCTAssertEqual(screen.runtime.value(of: "hips"), .list([.double(0), .double(1.8), .double(0)]))
        XCTAssertFalse(try XCTUnwrap(scenes.picture(0)).pixels == standing)
        XCTAssertFalse(scenes.isRunning)
        XCTAssertTrue(screen.runtime.handle("resume"))
        screen.frame(size, scale: 1, time: 0)
        XCTAssertTrue(scenes.isRunning)
        XCTAssertTrue(screen.runtime.handle("freeze"))
        screen.frame(size, scale: 1, time: 0)
        XCTAssertFalse(scenes.isRunning)
    }
}
