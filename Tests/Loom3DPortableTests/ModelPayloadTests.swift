import Foundation
import Loom3D
import LoomModelPayload
import XCTest

final class ModelPayloadTests: XCTestCase {
    func testPreviewLimitPresets() {
        XCTAssertEqual(ModelPreviewLimits.standard.words, [
            64 << 20, 4096, 1024, 32, 1_500_000, 2_000_000, 1024, 48 << 20,
            128 << 20, 256, 64, 16_384, 500_000, 256, 256, UInt64(Float(3600).bitPattern)
        ])
        XCTAssertEqual(ModelPreviewLimits.plugin.words, [
            4 << 20, 256, 128, 8, 100_000, 150_000, 512, 8 << 20,
            16 << 20, 128, 64, 4096, 65_536, 64, 128, UInt64(Float(600).bitPattern)
        ])
        XCTAssertEqual(ModelPreviewLimits.untrusted.words, [
            2 << 20, 64, 32, 4, 25_000, 35_000, 256, 4 << 20,
            8 << 20, 64, 16, 2048, 16_384, 32, 128, UInt64(Float(300).bitPattern)
        ])
    }

    func testASummaryReadsASliceAndNamesEachRefusal() throws {
        let words: [UInt32] = [
            0x334d4754, 1, 0, 0, 1,
            3, 1, 0, .max,
            0xc0000000, 0, 0, 0x3f800000, 0, 0, 0, 0x3f800000, 0,
            0, 1, 2
        ]
        let bytes = Data(words.flatMap { word in (0..<4).map { UInt8(truncatingIfNeeded: word >> (8 * $0)) } })
        let slice = (Data([7, 8, 9]) + bytes + Data([10])).dropFirst(3).dropLast()
        let summary = try ModelPreviewSummary(slice, limits: .plugin)
        XCTAssertEqual([summary.clips, summary.meshes, summary.vertices, summary.triangles], [0, 1, 3, 1])
        XCTAssertEqual(summary.lower, SIMD3(-2, 0, 0))
        XCTAssertEqual(summary.upper, SIMD3(1, 1, 0))
        var small = ModelPreviewLimits.plugin
        small.maxVertices = 2
        var none = Data(bytes.prefix(20))
        none[16] = 0
        let refused: [(Data, ModelPreviewLimits, ModelPreviewPayloadError)] = [
            (Data(), .plugin, .malformed), (bytes.dropLast(), .plugin, .malformed), (bytes, small, .limitExceeded), (none, .plugin, .empty)
        ]
        for (data, limits, error) in refused {
            XCTAssertThrowsError(try ModelPreviewSummary(data, limits: limits)) { XCTAssertEqual($0 as? ModelPreviewPayloadError, error) }
        }
    }

    func testTheDemoCharacterIsAValidPayload() throws {
        let summary = try ModelPreviewSummary(DemoCharacter3D.payload(), limits: .plugin)
        XCTAssertGreaterThan(summary.clips, 0)
        XCTAssertGreaterThan(summary.triangles, 0)
    }
}
