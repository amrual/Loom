import Foundation
import LoomCompiler
@testable import LoomCore
@testable import LoomDesktop
@testable import LoomRenderer
import XCTest

final class ShaderPassTests: XCTestCase {
    private static let shaders = """
    shader halves \"\"\"
    LOOM_FILL(halves) { return position.x < u.size.x * 0.5 ? half4(1, 0, 0, 1) : half4(0, 0, 1, 1); }
    \"\"\"
    shader mirror \"\"\"
    LOOM_LAYER_EFFECT(mirror) { return layer.sample(float2(u.size.x - position.x, position.y)); }
    \"\"\"
    shader paint \"\"\"
    LOOM_FILL(paint) { return half4(inputs.sample0(position / u.size)); }
    \"\"\"
    """

    private func shot(_ view: String, images: Images? = nil, keeping kept: URL? = nil) throws -> [UInt8] {
        let size = CGSize(width: 40, height: 20), document = try LoomCompiler.compile(Self.shaders + "\n" + view, trust: .app)
        let screen = try Screen(document: document, title: "", size: size, state: [:], images: images)
        let file = kept ?? FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString + ".png")
        defer { if kept == nil { try? FileManager.default.removeItem(at: file) } }
        XCTAssertTrue(try runLed(screen, Options(["pass.loom", "--scale", "1", "--wait", "0.2", "--shot", file.path])))
        return try XCTUnwrap(TestPNG.decode(Data(contentsOf: file))).rgba
    }

    func testAnImageFileIsReadIntoATexture() throws {
        let folder = try temporaryFolder()
        _ = try shot("MetalView(\"halves\").frame(width: 40, height: 20)", keeping: folder.appendingPathComponent("art.png"))
        let list = folder.appendingPathComponent("media.json")
        try Data(#"{"art": "art.png"}"#.utf8).write(to: list)
        for passes in ["", ", passes: [[\"shader\": \"mirror\"], [\"shader\": \"mirror\"]]"] {
            let shown = try shot("MetalView(\"paint\", textures: [[\"asset\": \"art\"]]\(passes)).frame(width: 40, height: 20)", images: Images(icons: nil, media: list))
            XCTAssertEqual([color(shown, 4), color(shown, 35)], [[255, 0, 0], [0, 0, 255]], passes)
        }
    }

    private func color(_ shown: [UInt8], _ x: Int) -> [UInt8] { Array(shown[(10 * 40 + x) * 4..<(10 * 40 + x) * 4 + 3]) }
}
