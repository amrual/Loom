@testable import LoomDesktop
@testable import LoomRenderer
import Foundation
import LoomCompiler
@testable import LoomCore
import LoomWireBytes
import XCTest

final class DocumentShaderTests: XCTestCase {
    private func picture(_ source: String, _ size: CGSize) throws -> [UInt8] {
        try Self.unpacked(pictureData(source, size, ["--scale", "2"], trust: .untrusted), Int(size.width) * 2, Int(size.height) * 2)
    }

    static func unpacked(_ file: Data, _ width: Int, _ height: Int) throws -> [UInt8] {
        let file = [UInt8](file)
        func number(_ at: Int) -> Int { file[at..<at + 4].reduce(0) { $0 << 8 | Int($1) } }
        XCTAssertEqual([number(16), number(20), Int(file[24]), Int(file[25])], [width, height, 8, 6])
        var at = 8, packed: [UInt8] = []
        while at + 12 <= file.count {
            let count = number(at)
            if file[at + 4..<at + 8].elementsEqual("IDAT".utf8) { packed += file[at + 8..<at + 8 + count] }
            at += count + 12
        }
        let row = width * 4, lines = try XCTUnwrap(LoomInflater.zlib(packed, expected: (row + 1) * height))
        var out = [UInt8](repeating: 0, count: row * height)
        for y in 0..<height {
            for x in 0..<row {
                let left = x < 4 ? 0 : Int(out[y * row + x - 4]), up = y == 0 ? 0 : Int(out[(y - 1) * row + x]), corner = x < 4 || y == 0 ? 0 : Int(out[(y - 1) * row + x - 4])
                let guess = left + up - corner, far = [left, up, corner].map { abs(guess - $0) }
                let paeth = far[0] <= far[1] && far[0] <= far[2] ? left : far[1] <= far[2] ? up : corner
                let base = [0, left, up, (left + up) / 2, paeth][Int(lines[y * (row + 1)])]
                out[y * row + x] = lines[y * (row + 1) + 1 + x] &+ UInt8(base)
            }
        }
        return out
    }

    private func builtInFills() throws -> [(name: String, source: String)] {
        let root = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("../../../../Sources/LoomUI/Shaders/LoomShaders.metal")
        let text = try String(contentsOf: root, encoding: .utf8).replacingOccurrences(of: "\r\n", with: "\n")
        var chunks = [""], depth = 0
        for line in text.components(separatedBy: "\n") where depth > 0 || !line.hasPrefix("#") {
            chunks[chunks.count - 1] += line + "\n"
            depth += line.filter { $0 == "{" }.count - line.filter { $0 == "}" }.count
            if depth == 0, line.contains("}") { chunks.append("") }
        }
        chunks = chunks.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
        let helpers = chunks.filter { $0.hasPrefix("static ") || $0.hasPrefix("constant ") }
        func name(_ helper: String) -> String {
            helper.prefix { !"([".contains($0) }.split(separator: " ").last.map(String.init) ?? ""
        }
        return try ["gradient", "aurora", "meshGradient"].map { fill in
            let body = try XCTUnwrap(chunks.first { $0.contains("LOOM_FILL(loom_\(fill))") })
            var used = body
            for helper in helpers.reversed() where used.contains(name(helper)) { used = helper + "\n" + used }
            return ("own_\(fill)", used.replacingOccurrences(of: "loom_\(fill))", with: "own_\(fill))"))
        }
    }

    func testEffectsReadAndMoveTheContent() throws {
        let halves = "HStack(spacing: 0) { Rect().fill(\"#FF0000\").frame(width: 20, height: 40) Rect().fill(\"#0000FF\").frame(width: 20, height: 40) }.frame(width: 40, height: 40)"
        let bytes = try picture("""
        shader swap \"""
        LOOM_COLOR_EFFECT(swap) { return half4(color.b, color.g, color.r, color.a); }
        \"""
        shader shove \"""
        LOOM_DISTORTION_EFFECT(shove) { return position - float2(u.args[0].x, 0); }
        \"""
        shader mirror \"""
        LOOM_LAYER_EFFECT(mirror) { return layer.sample(float2(u.size.x - position.x, position.y)); }
        \"""
        HStack(spacing: 0) {
            \(halves).colorEffect("swap")
            \(halves).distortionEffect("shove", 10)
            \(halves).layerEffect("mirror")
        }.fillWidth().fillHeight()
        """, CGSize(width: 120, height: 40))
        func color(_ x: Int) -> [UInt8] { let at = (40 * 240 + x * 2) * 4; return Array(bytes[at..<at + 3]) }
        let red: [UInt8] = [255, 0, 0], blue: [UInt8] = [0, 0, 255]
        XCTAssertEqual([color(10), color(30)], [blue, red])
        XCTAssertEqual([color(55), color(65), color(75)], [red, red, blue])
        XCTAssertFalse([red, blue].contains(color(44)))
        XCTAssertEqual([color(90), color(110)], [blue, red])
    }

    func testAnAppDocumentPacksAColorIntoOneArgument() throws {
        let unpack = "half4(half3(float3(floor(u.args[0].x / 65536.0), floor(fmod(u.args[0].x, 65536.0) / 256.0), fmod(u.args[0].x, 256.0)) / 255.0), 1.0h)"
        let bytes = try picture("""
        shader packed \"""
        LOOM_FILL(packed) { return \(unpack); }
        \"""
        shader painted \"""
        LOOM_COLOR_EFFECT(painted) { return \(unpack); }
        \"""
        HStack(spacing: 0) {
            MetalView("packed", 16728128).frame(width: 40, height: 40)
            Rect().fill("#0000FF").frame(width: 40, height: 40).colorEffect("painted", 16728128)
        }
        """, CGSize(width: 80, height: 40))
        for x in [20, 60] { XCTAssertEqual(Array(bytes[(40 * 160 + x * 2) * 4..<(40 * 160 + x * 2) * 4 + 4]), [255, 64, 64, 255], "\(x)") }
    }

    func testABlockReplacesTheBuiltInShaderOfItsName() throws {
        let block = "shader gradient \"\"\"\nLOOM_FILL(gradient) { return half4(0.0h, 1.0h, 0.0h, 1.0h); }\n\"\"\"\n"
        let bytes = try picture(block + "MetalView(\"gradient\").frame(width: 100, height: 60)", CGSize(width: 100, height: 60))
        XCTAssertEqual(Array(bytes[(60 * 200 + 100) * 4..<(60 * 200 + 100) * 4 + 4]), [0, 255, 0, 255])
    }

    func testAStillFillLargerThan128PixelsIsOnTheScreen() throws {
        let block = "shader plain \"\"\"\nLOOM_FILL(plain) { return half4(0.0h, 1.0h, 0.0h, 1.0h); }\n\"\"\"\n"
        for side in [60, 200] {
            let bytes = try picture(block + "MetalView(\"plain\").frame(width: \(side), height: \(side))", CGSize(width: side, height: side))
            XCTAssertEqual(Array(bytes[(side * side * 2 + side) * 4..<(side * side * 2 + side) * 4 + 4]), [0, 255, 0, 255], "\(side) pt")
        }
    }

    private static let plain = """
    shader plain \"""
    LOOM_FILL(plain) { return loom_color(u.args[0]); }
    \"""
    shader stamp \"""
    LOOM_INSTANCE(stamp) { return loom_color(u.args[0]); }
    \"""
    shader middle \"""
    LOOM_PLACE(middle) { return float4x4(float4(u.size * 0.5, u.size.x, 0), float4(1), float4(0), float4(1, 0, 0, 0)); }
    \"""
    shader cover \"""
    LOOM_COLOR_EFFECT(cover) { return loom_color(u.args[0]); }
    \"""

    """

    func testATranslucentColorIsMultipliedByItsOpacityOnce() throws {
        let red = "\"#FF000080\"", side = 40
        let views = [
            "Rect().fill(\(red))",
            "MetalView(\"plain\", \(red))",
            "MetalView(\"stamp\", \(red), instances: 1, place: \"middle\")",
            "Rect().fill(\"#0000FF\").colorEffect(\"cover\", \(red))",
            "MetalView(\"plain\", \(red)).cornerRadius(8).clip()",
            "MetalView(\"plain\", \(red)).rotation(90)"
        ]
        let width = views.count * side
        let bytes = try picture(Self.plain + """
        HStack(spacing: 0) {
            \(views.map { "\($0).frame(width: \(side), height: \(side))" }.joined(separator: "\n    "))
        }.fillWidth().fillHeight().background("#FFFFFF")
        """, CGSize(width: width, height: side))
        for (i, view) in views.enumerated() {
            let at = (side * width * 2 + (i * side + side / 2) * 2) * 4
            XCTAssertEqual(Array(bytes[at..<at + 4]), [255, 127, 127, 255], view)
        }
    }

    func testAGlowOnlyMixesItsColorWithThePictureBelow() throws {
        let light: [Int] = [255, 230, 153], size = CGSize(width: 60, height: 60)
        let glow = "half4(half3(1.0, 0.902, 0.6), 1) * half(saturate(1 - length(PLACE - 0.5) * 2))"
        let shaders = """
        shader glow \"""
        LOOM_FILL(glow) { return \(glow.replacingOccurrences(of: "PLACE", with: "position / u.size")); }
        \"""
        shader spark \"""
        LOOM_INSTANCE(spark) { return \(glow.replacingOccurrences(of: "PLACE", with: "instance.uv")); }
        \"""

        """
        func page(_ view: String) throws -> [UInt8] {
            try picture(Self.plain + shaders + "ZStack { Rect().gradient(colors: [\"#1030A0\", \"#E05010\"], angle: 0).fillWidth().fillHeight()\n\(view) }", size)
        }
        let below = try page("")
        for view in ["MetalView(\"glow\")", "MetalView(\"spark\", instances: 1, place: \"middle\")"] {
            let shown = try page("\(view).frame(width: 60, height: 60)")
            var outside = 0, changed = 0
            for at in shown.indices where at % 4 < 3 {
                let low = min(Int(below[at]), light[at % 4]), high = max(Int(below[at]), light[at % 4])
                if !(low - 1...high + 1).contains(Int(shown[at])) { outside += 1 }
                if shown[at] != below[at] { changed += 1 }
            }
            XCTAssertEqual(outside, 0, view)
            XCTAssertGreaterThan(changed, 10_000, view)
        }
    }

    private func frames(_ source: String, reducesMotion: Bool = false) throws -> [Bool] {
        let stage = try PaintStage(source, CGSize(width: 40, height: 40), paper: .clear, trust: .untrusted)
        hold(LoomStandardLibrary.reduceMotionOverride, reducesMotion) { LoomStandardLibrary.reduceMotionOverride = $0 }
        return [1, 1.1, 1.2].map { stage.frame($0) != nil }
    }

    func testOnlyAnAnimatedProgramAsksForFrames() throws {
        let block = "shader wave \"\"\"\nLOOM_FILL(wave) { return half4(half(fract(u.time)), 0.0h, 0.0h, 1.0h); }\n\"\"\"\n"
        XCTAssertEqual(try frames(block + "MetalView(\"wave\", animated: true).frame(width: 40, height: 40)"), [true, true, true])
        XCTAssertEqual(try frames(block + "MetalView(\"wave\", animated: true).frame(width: 40, height: 40)", reducesMotion: true), [false, false, false])
        XCTAssertEqual(try frames(block + "MetalView(\"wave\").frame(width: 40, height: 40)"), [false, false, false])
    }

    func testMovingFillsShareTheWorkOfAFrame() throws {
        let images = try Images(icons: nil, media: nil), type = Typesetter(palette: try Palette(file: nil, name: "Day"), images: images)
        let (_, source) = try builtInFills()[1]
        let session = LoomLayoutSession(document: try LoomCompiler.compile("shader own_aurora \"\"\"\n\(source)\n\"\"\"\nVStack { MetalView(\"own_aurora\") MetalView(\"own_aurora\") }", trust: .untrusted), measurer: type)
        _ = session.layout(in: CGSize(width: 400, height: 400))
        let fills = PortableFills(session.runtime.document), arguments = ShaderArguments([], type.palette)
        var views: [Element] = []
        try XCTUnwrap(session.runtime.root).forEachDescendant { if $0.style.shader != .null { views.append($0) } }
        func width(_ view: Int, _ side: Double, _ time: Float, moving: Bool = true) throws -> Int {
            try XCTUnwrap(fills.picture("own_aurora", for: views[view], size: CGSize(width: side, height: side), magnitude: 2, arguments: arguments, time: time, moving: moving, turn: 1)).width
        }
        XCTAssertEqual(try width(0, 200, 1), 400)
        XCTAssertLessThan(try width(1, 200, 1), 300)
        fills.finish(turn: 1)
        XCTAssertEqual(try width(1, 200, 2), 400)
        XCTAssertLessThan(try width(0, 400, 2), 800)
        XCTAssertEqual(try width(0, 400, 2, moving: false), 800)
    }
}
