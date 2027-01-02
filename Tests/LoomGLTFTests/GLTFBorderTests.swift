import Foundation
import Loom3D
@testable import LoomGLTF
import LoomModelPayload
import XCTest

final class GLTFBorderTests: XCTestCase {
    func testJSONNestingStopsAt128WhateverTheOptionSays() {
        var options = GLTFImportOptions.standard
        options.maxJSONDepth = 1000
        func nested(_ depth: Int) -> Data {
            let arrays = String(repeating: "[", count: depth - 1) + String(repeating: "]", count: depth - 1)
            return Data("{\"asset\":{\"version\":\"2.0\"},\"extras\":\(arrays)}".utf8)
        }
        XCTAssertThrowsError(try GLTFImporter.payload(from: nested(128), options: options)) {
            XCTAssertEqual($0 as? GLTFError, .malformed("model has no triangle meshes"))
        }
        XCTAssertThrowsError(try GLTFImporter.payload(from: nested(129), options: options)) {
            XCTAssertEqual($0 as? GLTFError, .limitExceeded("JSON nesting is deeper than 128"))
        }
    }

    func testEveryNumberGoesToRustInItsPlace() {
        var options = GLTFImportOptions.standard
        options.limits.maxFileSize = 1
        options.limits.maxMeshes = 2
        options.limits.maxMaterials = 3
        options.limits.maxTextures = 4
        options.limits.maxVertices = 5
        options.limits.maxTriangles = 6
        options.limits.maxTextureDimension = 7
        options.limits.maxTextureBytes = 8
        options.limits.maxPayloadBytes = 9
        options.limits.maxJoints = 10
        options.limits.maxAnimationClips = 11
        options.limits.maxKeyframesPerTrack = 12
        options.limits.maxTotalKeyframes = 13
        options.limits.maxEventsPerClip = 14
        options.limits.maxNameBytes = 15
        options.limits.maxAnimationDuration = Float(bitPattern: 16)
        options.maxJSONDepth = 17
        XCTAssertEqual(options.words, (1...17).map { UInt64($0) })
        options.maxJSONDepth = 1000
        XCTAssertEqual(options.words.last, 128)
    }

    func testEachTrustGivesRustItsOwnLimits() {
        for options in [GLTFImportOptions.standard, .plugin, .untrusted] {
            XCTAssertEqual(options.words, options.limits.words + [48])
        }
    }

    private func model(depth: Int) -> Data {
        var corners = Data()
        for value: Float in [0, 0, 0, 1, 0, 0, 0, 1, 0] {
            for shift in stride(from: 0, to: 32, by: 8) { corners.append(UInt8(truncatingIfNeeded: value.bitPattern >> shift)) }
        }
        let chain = (0..<depth).map { "{\"children\":[\($0 + 1)]}," }.joined()
        let json = """
        {"asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0]}],"nodes":[\(chain){"mesh":0}],
        "meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],
        "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3"}],"bufferViews":[{"buffer":0,"byteLength":36}],
        "buffers":[{"byteLength":36,"uri":"data:application/octet-stream;base64,\(corners.base64EncodedString())"}]}
        """
        return Data(json.utf8)
    }

    func testThreadsReadAtOnceThroughTheKeptBuffer() throws {
        let models = [model(depth: 0), model(depth: 3)]
        let expected = try models.map { try GLTFImporter.payload(from: $0) }
        DispatchQueue.concurrentPerform(iterations: 200) { i in
            XCTAssertEqual(try? GLTFImporter.payload(from: models[i % 2]), expected[i % 2])
        }
    }

    func testASliceOfDataIsReadFromItsOwnStart() throws {
        let glb = DemoGLTF3D.glb()
        let slice = (Data([1, 2, 3]) + glb + Data([4, 5]))[3..<(3 + glb.count)]
        XCTAssertTrue(GLTFImporter.isGLB(slice))
        XCTAssertEqual(try GLTFImporter.payload(from: slice, options: .plugin), try GLTFImporter.payload(from: glb, options: .plugin))
    }

    func testExternalBuffersAreRefusedEvenWhenRepeatedOrEscaped() {
        for name in ["a.bin", "a%20b.bin", "../a.bin"] {
            let buffer = #"{"byteLength":4,"uri":"\#(name)"}"#
            let model = #"{"asset":{"version":"2.0"},"buffers":[\#(buffer),\#(buffer)]}"#
            XCTAssertThrowsError(try GLTFImporter.payload(from: Data(model.utf8))) {
                XCTAssertEqual($0 as? GLTFError, .unsupported("external resource \(name) is not available; embed it or use .glb"))
            }
        }
    }
}
