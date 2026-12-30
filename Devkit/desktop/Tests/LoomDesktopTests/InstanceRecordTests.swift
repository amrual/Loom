@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
@testable import LoomCore
@_spi(LoomDesktop) import LoomUI
import XCTest

final class InstanceRecordTests: XCTestCase {
    private let shader = """
    shader halves \"\"\"
    LOOM_INSTANCE(halves) {
        return instance.uv.x < 0.5 && u.targetSize.x == u.size.x * u.scale ? half4(half3(instance.args.rgb), 1) * half(instance.opacity) : half4(0);
    }
    \"\"\"

    """

    private func shot(_ source: String, scale: Int = 1, trust: LoomTrust = .app, state: [String: Value] = [:]) throws -> Data {
        let screen = try Screen(document: LoomCompiler.compile(source, trust: trust), title: "", size: CGSize(width: 16, height: 16), state: state, trust: trust)
        let id = loom_image_create()
        defer { loom_image_close(id) }
        screen.images.host = { name, _ in
            guard name == "pair" else { return nil }
            let rgba: [UInt8] = [255, 0, 0, 255, 0, 0, 255, 255]
            XCTAssertTrue(loom_image_show(id, 2, 1, rgba, rgba.count))
            return HostPicture(id: id)
        }
        return try pictureData(screen, ["--scale", "\(scale)"])
    }

    func testCheckedInstancesTurnScaleAndClipTheirLocalCoordinates() throws {
        let source = shader + """
        MetalView("halves", instances: [
            ["x": 8, "y": 8, "width": 8, "height": 4, "rotation": 90, "scale": 1.5, "args": [1, 0, 0]],
            ["x": 2, "y": 16, "width": 8, "height": 6, "args": [0, 0, 1]]
        ]).frame(width: 16, height: 16)
        """
        let reference = ##"""
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").frame(width: 6, height: 6).offset(x: 5, y: 2)
            Rect().fill("#0000ff").frame(width: 2, height: 3).offset(x: 0, y: 13)
        }.frame(width: 16, height: 16)
        """##
        for scale in [1, 2] {
            let expected = try shot(reference, scale: scale)
            for trust in [LoomTrust.untrusted, .user, .app] {
                XCTAssertEqual(try shot(source, scale: scale, trust: trust), expected)
            }
        }
    }

    func testGridCellsSampleTheirOwnRegion() throws {
        let source = """
        MetalView("atlas", instances: [
            ["x": 4, "y": 8, "width": 8, "height": 16, "cell": 1],
            ["x": 12, "y": 8, "width": 8, "height": 16]
        ], textures: [["asset": "pair", "grid": [2, 1], "filter": "nearest"]]).frame(width: 16, height: 16)
        """
        let reference = ##"""
        HStack(spacing: 0) {
            Rect().fill("#0000ff").frame(width: 8, height: 16)
            Rect().fill("#ff0000").frame(width: 8, height: 16)
        }
        """##
        let expected = try shot(reference)
        XCTAssertEqual(try shot(source), expected)
        let tiles = """
        shader tiles \"\"\"
        LOOM_INSTANCE(tiles) {
            if (instance.cellRect.z != 0.5 || instance.cell + instance.index != 1.0) { return half4(0); }
            return inputs.sample0(instance.cellUV) * half(instance.opacity);
        }
        \"\"\"

        """
        XCTAssertEqual(try shot(tiles + source.replacingOccurrences(of: "atlas", with: "tiles")), expected)
    }

    func testInstanceLimitAppliesToRecordsFromState() throws {
        let source = shader + """
        state bars = []
        MetalView("halves", instances: bars).frame(width: 16, height: 16)
        """
        let bar: Value = ["x": 8, "y": 8, "width": 4, "height": 2, "args": [1, 0, 0]]
        let full = Array(repeating: bar, count: LoomShaderCode.maxInstances)
        let extra: [String: Value] = ["bars": .list(full + [bar])]
        let empty = try shot(source)
        let painted = try shot(source, trust: .untrusted, state: ["bars": .list(full)])
        XCTAssertNotEqual(painted, empty)
        XCTAssertEqual(try shot(source, trust: .user, state: extra), empty)
        XCTAssertEqual(try shot(source, state: extra), painted)
    }

    func testBrightColorsClampBeforeTheNextInstanceBlends() throws {
        let source = """
        shader bright \"\"\"
        LOOM_INSTANCE(bright) { return instance.index == 0.0 ? half4(4, 0, 0, 1) : half4(0, 0, 0, 0.5); }
        \"\"\"
        MetalView("bright", instances: [["x": 8, "y": 8, "width": 16, "height": 16], ["x": 8, "y": 8, "width": 16, "height": 16]]).frame(width: 16, height: 16)
        """
        XCTAssertEqual(try shot(source), try shot(##"Rect().fill("#800000").frame(width: 16, height: 16)"##))
    }

    func testAShaderWithoutItsImageStillDraws() throws {
        let source = """
        shader framed \"\"\"
        LOOM_INSTANCE(framed) { return inputs.sample0(instance.cellUV) + half4(0, 0, 1, 1) * half(instance.cellRect.z); }
        \"\"\"
        MetalView("framed", instances: [["x": 8, "y": 8, "width": 16, "height": 16, "cell": 1]], textures: [["asset": "missing", "grid": [2, 1]]]).frame(width: 16, height: 16)
        """
        XCTAssertEqual(try shot(source), try shot(##"Rect().fill("#0000ff").frame(width: 16, height: 16)"##))
    }

    func testAShaderReadsTwoTexturesOfAnyKind() throws {
        func picture(_ textures: String) throws -> Data {
            try shot("""
            shader specks \"\"\"
            LOOM_INSTANCE(specks) { return half4(inputs.sample0(instance.uv).r, inputs.sample1(instance.uv).b, 0.0h, 1.0h); }
            \"\"\"
            MetalView("specks", instances: [["x": 8, "y": 8, "width": 16, "height": 16]], textures: [\(textures)]).frame(width: 16, height: 16)
            """)
        }
        func halves(_ left: String, _ right: String) throws -> Data {
            try shot("HStack(spacing: 0) { Rect().fill(\"\(left)\").frame(width: 8, height: 16) Rect().fill(\"\(right)\").frame(width: 8, height: 16) }")
        }
        let values = "[\"values\": [0, 1], \"width\": 2, \"height\": 1]"
        for pair in ["[\"asset\": \"pair\", \"filter\": \"nearest\"]", "[\"asset\": \"pair\", \"filter\": \"nearest\", \"wrap\": \"repeat\"]"] {
            XCTAssertEqual(try picture(values + ", " + pair), try halves("#000000", "#FFFF00"), pair)
            XCTAssertEqual(try picture(pair + ", " + pair), try halves("#FF0000", "#00FF00"), pair)
        }
        XCTAssertEqual(try picture("[\"element\": \"title\", \"wrap\": \"zero\"]"), try halves("#000000", "#000000"))
    }

    func testAListWithAPlaceShaderIsNotDrawnAsRecords() throws {
        let place = """
        shader spot \"\"\"
        LOOM_PLACE(spot) { return float4x4(float4(8, 8, 16, 0), float4(1, 0, 0, 1), float4(0), float4(1, 0, 0, 0)); }
        \"\"\"

        """
        let source = shader + place + """
        state bars = []
        MetalView("halves", instances: bars, place: "spot").frame(width: 16, height: 16)
        """
        let bars: [String: Value] = ["bars": [["x": 8, "y": 8, "width": 16, "height": 16, "args": [1, 0, 0]]]]
        XCTAssertEqual(try shot(source, state: bars), try shot(source))
    }
}
