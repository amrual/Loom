import Foundation
import XCTest
@testable import LoomCompiler
import LoomCore

final class PreludeFamilyTests: XCTestCase {
    private let core = """
    let pageInset = 20
    component Card(title) { Text(title).padding(pageInset) }
    """

    private func bundle(chat: String = "component ChatBubble(text) { Card(title: text).id(\"bubble\") }", stars: String = "let starInk = \"accent\"\ncomponent StarBadge(count) { Text(\"\\(count)\").color(starInk) }") -> LoomPreludeBundle {
        LoomPreludeBundle(core: core, families: [.init(name: "chat", text: chat), .init(name: "stars", text: stars)])
    }

    func testTheBundleTextRoundTripsAndStaysOneLoomFile() throws {
        let made = bundle()
        XCTAssertEqual(LoomPreludeBundle(made.text), made)
        XCTAssertNil(LoomPreludeBundle(core))
        XCTAssertEqual(Set(LoomPreludeNames.declared(in: made.families[1].text)), ["starInk", "StarBadge"])
        let monolithic = try LoomCompiler.compile("StarBadge(count: 3)", prelude: made.text.replacingOccurrences(of: LoomPreludeBundle.marker, with: "// "))
        let split = try LoomCompiler.compile("StarBadge(count: 3)", prelude: made.text)
        XCTAssertEqual(split.encoded(), monolithic.encoded())
    }

    #if !os(macOS)
    func testAScreenWithItsOwnShaderIsBuiltWithTheSourceOfTheShader() throws {
        let manager = FileManager.default, root = manager.temporaryDirectory.appendingPathComponent("loom-shader-\(UUID().uuidString)"), source = root.appendingPathComponent("Loom"), output = root.appendingPathComponent("Output")
        try manager.createDirectory(at: source, withIntermediateDirectories: true)
        defer { try? manager.removeItem(at: root) }
        let shader = "LOOM_COLOR_EFFECT(tint) { return half4(1, 0, 0, 1); }"
        try "shader tint \"\"\"\n\(shader)\n\"\"\"\nRect().fillWidth().fillHeight()".write(to: source.appendingPathComponent("dust.loom"), atomically: true, encoding: .utf8)
        let result = LoomScreenBuild.buildFolder(source: source, output: output, cache: root.appendingPathComponent("Cache"), identity: "test", prelude: { try LoomCompiler.PreparedPrelude("") }, libraries: { .standard }, log: { XCTFail($0) })
        XCTAssertTrue(result.ok)
        XCTAssertEqual(result.compiled, ["dust.loom"])
        let document = try Document(data: Data(contentsOf: output.appendingPathComponent("dust.loomb")), limits: .bundled)
        XCTAssertEqual(LoomShaderCode.shaders(in: document.meta).map(\.name), ["tint"])
        XCTAssertNil(document.meta["shaderLibrary"])
    }
    #endif
}
