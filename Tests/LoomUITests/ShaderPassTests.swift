import AppKit
import Metal
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ShaderPassTests: XCTestCase {
    func testPoolReusesAndStaysBounded() throws {
        guard let device = LoomShaders.shared.device else { throw XCTSkip("Metal device required") }
        let pool = LoomPassTexturePool()
        let a = try XCTUnwrap(pool.target(width: 64, height: 32, device: device))
        pool.give([a])
        let b = try XCTUnwrap(pool.target(width: 64, height: 32, device: device))
        XCTAssertTrue(a === b)
        XCTAssertEqual(pool.created, 1)
        var held: [MTLTexture] = [b]
        while let t = pool.target(width: 1024, height: 1024, device: device) { held.append(t) }
        XCTAssertLessThanOrEqual(pool.bytes, LoomPassTexturePool.byteLimit)
        XCTAssertNil(pool.target(width: 1024, height: 1024, device: device))
        pool.give(held)
        XCTAssertLessThanOrEqual(pool.idleCount * 1024 * 1024 * 4, LoomPassTexturePool.idleLimit + 64 * 32 * 4)
        XCTAssertNotNil(pool.target(width: 1024, height: 1024, device: device))
        pool.drain()
        XCTAssertEqual(pool.idleCount, 0)
        XCTAssertNil(pool.target(width: 0, height: 4, device: device))
    }

    private func upload(_ alpha: (Int, Int) -> UInt8, width: Int, height: Int) throws -> MTLTexture {
        let texture = try XCTUnwrap(LoomShaders.shared.makeTexture(width: width, height: height))
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        for y in 0..<height {
            for x in 0..<width {
                let a = alpha(x, y)
                for c in 0..<4 { bytes[(y * width + x) * 4 + c] = a }
            }
        }
        texture.replace(region: MTLRegionMake2D(0, 0, width, height), mipmapLevel: 0, withBytes: bytes, bytesPerRow: width * 4)
        return texture
    }

    private func blurred(_ pass: String, _ content: MTLTexture) throws -> [UInt8] {
        let source = "Rect().fill(\"#fff\").layerEffect(\"identity\", passes: [[\(pass)]])"
        return bytes(try ShadedPage(source, width: CGFloat(content.width), height: CGFloat(content.height)).state.picture(over: content))
    }

    func testFailedBlurDoesNotCacheAnUnsubmittedSource() throws {
        let shaders = LoomShaders.shared
        guard LoomShaders.isAvailable, shaders.passBuiltins.count == 2 else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let pages = try ["#FF0000", "#00FF00"].map { try ShadedPage("MetalView(\"gradient\", \"\($0)\", \"\($0)\", passes: [[\"blur\": 1, \"edge\": \"extend\"]])", width: 8, height: 8) }
        let frames = try pages.map { try XCTUnwrap($0.state.frame(XCTUnwrap($0.state.programs(shaders)), over: nil, time: 0)) }
        let pool = LoomPassTexturePool(byteLimit: 2 * LoomTexturePoolModel<MTLTexture>.cost(width: 8, height: 8)), run = LoomSceneRun(pool: pool)
        let target = try XCTUnwrap(shaders.makeTexture(width: 8, height: 8, renderTarget: true))
        func draw(_ frame: LoomShaderFrame) throws -> Bool {
            let buffer = try XCTUnwrap(shaders.queue?.makeCommandBuffer())
            defer {
                buffer.commit()
                buffer.waitUntilCompleted()
            }
            return run.draw(frame.list, time: 0, isStill: true, shaders: frame.programs, inputs: frame.pictures, samplers: frame.samplers, into: target, in: buffer)
        }
        let held = try XCTUnwrap(pool.target(width: 8, height: 8, device: XCTUnwrap(shaders.device)))
        XCTAssertFalse(try draw(frames[0]), "no texture is left for the blur")
        pool.give([held])
        for (frame, reuses, green) in [(frames[0], 0, 0), (frames[0], 1, 0), (frames[1], 1, 255)] {
            XCTAssertTrue(try draw(frame))
            XCTAssertEqual(run.reuses, reuses, "only the same source that was drawn whole is used again")
            let middle = bytes(try XCTUnwrap(LoomShaders.readBack(target)))[(4 * 8 + 4) * 4 ..< (4 * 8 + 4) * 4 + 4]
            XCTAssertEqual(middle.map(Int.init).sorted(), [0, 0, 255, 255])
            XCTAssertEqual(Int(middle[middle.startIndex + 1]), green)
        }
    }

    func testSeparableBlurMatchesReference() throws {
        guard LoomShaders.isAvailable, LoomShaders.shared.passBuiltins.count == 2 else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let width = 48, height = 48
        let content = try upload({ x, _ in x >= 22 && x < 26 ? 255 : 0 }, width: width, height: height)
        let sigma: Float = 3
        let out = try blurred("\"blur\": \(sigma)", content)
        let reach = Int((sigma * 3).rounded(.up))
        var weights = (0...reach).map { Float(exp(-Double($0 * $0) / Double(2 * sigma * sigma))) }
        let total = weights[0] + 2 * weights[1...].reduce(0, +)
        weights = weights.map { $0 / total }
        var worst = 0
        let row = height / 2
        for x in 0..<width {
            var expected: Float = 0
            for k in -reach...reach where x + k >= 22 && x + k < 26 { expected += weights[abs(k)] * 255 }
            let got = Int(out[(row * width + x) * 4 + 3])
            worst = max(worst, abs(got - Int(expected.rounded())))
        }
        XCTAssertLessThanOrEqual(worst, 2)
        XCTAssertLessThan(out[(row * width + 23) * 4 + 3], 250)
        XCTAssertGreaterThan(out[(row * width + 18) * 4 + 3], 10)
        let reduced = try blurred("\"blur\": \(sigma), \"scale\": 0.5", content)
        var fullSum = 0, reducedSum = 0
        for x in 0..<width {
            fullSum += Int(out[(row * width + x) * 4 + 3])
            reducedSum += Int(reduced[(row * width + x) * 4 + 3])
        }
        XCTAssertEqual(Double(reducedSum), Double(fullSum), accuracy: Double(fullSum) * 0.04)
        let big = try blurred(#""blur": 60"#, content)
        XCTAssertGreaterThan(big[(row * width + 2) * 4 + 3], 0)
        XCTAssertLessThan(big[(row * width + 24) * 4 + 3], 40)
    }

    func testBlurAndScaleTakeOneValuePerAxisAndBlurCanExtendEdges() throws {
        XCTAssertNoThrow(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["blur": [4, 0], "edge": "extend", "scale": [1, 0.5]]])"#, trust: .user))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["blur": [1, 2, 3]]])"#, trust: .app))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["blur": 2, "edge": "wrap"]])"#, trust: .app))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["shader": "grayscale", "edge": "extend"]])"#, trust: .app))

        guard LoomShaders.isAvailable, LoomShaders.shared.passBuiltins.count == 2 else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let width = 48, height = 48
        let square = try upload({ x, y in x >= 18 && x < 30 && y >= 18 && y < 30 ? 255 : 0 }, width: width, height: height)
        let horizontal = try blurred(#""blur": [3, 0]"#, square)
        func alpha(_ p: [UInt8], _ x: Int, _ y: Int) -> Int { Int(p[(y * width + x) * 4 + 3]) }
        XCTAssertGreaterThan(alpha(horizontal, 15, 24), 20)
        XCTAssertEqual(alpha(horizontal, 24, 15), 0)
        XCTAssertGreaterThan(alpha(horizontal, 24, 18), 230)
        XCTAssertEqual(alpha(horizontal, 24, 18), alpha(horizontal, 24, 24), accuracy: 1)

        let white = try upload({ _, _ in 255 }, width: width, height: height)
        let cleared = try blurred(#""blur": 4"#, white)
        let extended = try blurred(#""blur": 4, "edge": "extend""#, white)
        XCTAssertLessThan(alpha(cleared, 0, 0), 200)
        XCTAssertGreaterThanOrEqual(alpha(extended, 0, 0), 254)
        XCTAssertGreaterThanOrEqual(alpha(extended, 47, 30), 254)

        let rows = try upload({ _, y in y % 2 == 0 ? 255 : 0 }, width: width, height: height)
        let columns = try upload({ x, _ in x % 2 == 0 ? 255 : 0 }, width: width, height: height)
        let squeeze = #""blur": 0.3, "scale": [1, 0.25]"#
        let squeezedRows = try blurred(squeeze, rows)
        let squeezedColumns = try blurred(squeeze, columns)
        var rowRange = (255, 0), columnRange = (255, 0)
        for y in 8..<40 {
            rowRange = (min(rowRange.0, alpha(squeezedRows, 24, y)), max(rowRange.1, alpha(squeezedRows, 24, y)))
        }
        for x in 8..<40 {
            columnRange = (min(columnRange.0, alpha(squeezedColumns, x, 24)), max(columnRange.1, alpha(squeezedColumns, x, 24)))
        }
        XCTAssertLessThan(rowRange.1 - rowRange.0, 60)
        XCTAssertGreaterThan(columnRange.1 - columnRange.0, 120)
    }

    private func softwareSample(_ image: CGImage, _ x: Int, _ y: Int) throws -> [Int] {
        let pixels = try XCTUnwrap(image.dataProvider?.data as Data?)
        let i = y * image.bytesPerRow + x * 4
        return pixels[i..<(i + 4)].map(Int.init)
    }

    func testSoftwareBlurRepeatsTheRectangleEdgesAndMixesInLight() throws {
        let width = 48, height = 40
        let ctx = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.setFillColor(CGColor(colorSpace: LoomRasterSpace.sRGB, components: [1, 0, 0, 1])!)
        ctx.fill(CGRect(x: 8, y: CGFloat(height - 4 - 16), width: 12, height: 16))
        ctx.setFillColor(CGColor(colorSpace: LoomRasterSpace.sRGB, components: [0, 0, 1, 1])!)
        ctx.fill(CGRect(x: 20, y: CGFloat(height - 4 - 16), width: 12, height: 16))
        let content = try XCTUnwrap(ctx.makeImage())
        let size = CGSize(width: width, height: height)
        let within = LoomShaderPass(name: nil, radius: 3, radiusY: 1, scale: 1, within: SIMD4(8, 4, 24, 16), linearLight: true)
        let out = try XCTUnwrap(LoomSoftwarePasses.apply([within], to: content, size: size, scale: 1))
        XCTAssertEqual(out.width, width)
        XCTAssertEqual(out.height, height)
        for (x, y) in [(0, 0), (0, 39), (2, 20)] { XCTAssertEqual(try softwareSample(out, x, y), [255, 0, 0, 255], "\(x), \(y)") }
        for (x, y) in [(47, 0), (47, 39), (40, 30)] { XCTAssertEqual(try softwareSample(out, x, y), [0, 0, 255, 255], "\(x), \(y)") }
        let seam = try softwareSample(out, 20, 2)
        XCTAssertEqual(seam[3], 255)
        XCTAssertGreaterThan(seam[0], 100)
        XCTAssertGreaterThan(seam[2], 100)

        let stripes = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        stripes.setFillColor(CGColor(colorSpace: LoomRasterSpace.sRGB, components: [1, 1, 1, 1])!)
        stripes.fill(CGRect(x: 0, y: 0, width: width, height: height))
        stripes.setFillColor(CGColor(colorSpace: LoomRasterSpace.sRGB, components: [0, 0, 0, 1])!)
        for x in stride(from: 1, to: width, by: 2) { stripes.fill(CGRect(x: x, y: 0, width: 1, height: height)) }
        let striped = try XCTUnwrap(stripes.makeImage())
        let gamma = try XCTUnwrap(LoomSoftwarePasses.apply([LoomShaderPass(name: nil, radius: 4, scale: 1, extendsEdges: true)], to: striped, size: size, scale: 1))
        let light = try XCTUnwrap(LoomSoftwarePasses.apply([LoomShaderPass(name: nil, radius: 4, scale: 1, extendsEdges: true, linearLight: true)], to: striped, size: size, scale: 1))
        XCTAssertEqual(try softwareSample(gamma, 24, 20)[0], 128, accuracy: 8)
        XCTAssertEqual(try softwareSample(light, 24, 20)[0], 188, accuracy: 8)
        XCTAssertEqual(try softwareSample(light, 24, 20)[3], 255, accuracy: 1)
        let clear = try XCTUnwrap(LoomSoftwarePasses.apply([LoomShaderPass(name: nil, radius: 4, scale: 1)], to: striped, size: size, scale: 1))
        XCTAssertLessThan(try softwareSample(clear, 0, 20)[3], 230)
        XCTAssertNil(LoomSoftwarePasses.apply([LoomShaderPass(name: "grayscale", radius: 0, scale: 1)], to: striped, size: size, scale: 1))
        let wide = try XCTUnwrap(LoomSoftwarePasses.apply([LoomShaderPass(name: nil, radius: 40, scale: 1, extendsEdges: true)], to: striped, size: size, scale: 1))
        XCTAssertLessThan(wide.width, width)
        XCTAssertEqual(try softwareSample(wide, wide.width / 2, wide.height / 2)[3], 255)
    }

    private final class TwoToneImages: LoomImageSource {
        func handles(_ name: String) -> Bool { name.hasPrefix("tone:") }

        func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (CGImage?, Bool) -> Void) -> LoomImageRequest? {
            let ctx = CGContext(data: nil, width: 8, height: 8, bitsPerComponent: 8, bytesPerRow: 32, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)
            ctx?.setFillColor(CGColor(colorSpace: LoomRasterSpace.sRGB, components: [0, 0, 1, 1])!)
            ctx?.fill(CGRect(x: 0, y: 0, width: 8, height: 4))
            ctx?.setFillColor(CGColor(colorSpace: LoomRasterSpace.sRGB, components: [1, 0, 0, 1])!)
            ctx?.fill(CGRect(x: 0, y: 4, width: 8, height: 4))
            update(ctx?.makeImage(), false)
            return nil
        }
    }

    private func softwareStill(_ state: LoomShaderState, until done: (CGImage) throws -> Bool) throws -> CGImage {
        var image: CGImage?
        let deadline = Date().addingTimeInterval(5)
        while Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
            if let contents = state.stillLayer.contents, CFGetTypeID(contents as CFTypeRef) == CGImage.typeID {
                image = (contents as! CGImage)
                if try done(image!) { break }
            }
        }
        return try XCTUnwrap(image)
    }

    @MainActor func testSoftwareBlurKeepsAnImageUpright() throws {
        LoomShaders.forcesSoftwarePasses = true
        defer { LoomShaders.forcesSoftwarePasses = false }
        let document = try LoomCompiler.compile(#"""
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Image("tone:a").contentMode("stretch").frame(width: 24, height: 24).margin(leading: 12, top: 4)
            }.frame(width: 48, height: 36).layerEffect("identity", passes: [["blur": [1, 1], "within": [12, 4, 24, 24], "linear": true]]).id("target")
        }.frame(width: 48, height: 36)
        """#, trust: .app)
        let images = TwoToneImages()
        let view = openPage(document: document, frame: CGRect(x: 0, y: 0, width: 48, height: 36), images: images, trust: .app)
        let state = try XCTUnwrap(view.mountedLayer("target")?.shader)
        XCTAssertTrue(state.software)
        let blurred = try softwareStill(state) { try self.softwareSample($0, 0, 0)[3] == 255 }
        let k = blurred.width / 48
        XCTAssertGreaterThan(k, 0)
        for (x, y) in [(0, 0), (47, 0), (24, 2)] { XCTAssertEqual(try softwareSample(blurred, x * k, y * k), [255, 0, 0, 255], "\(x), \(y)") }
        for (x, y) in [(0, 35), (47, 35), (24, 33)] { XCTAssertEqual(try softwareSample(blurred, x * k, y * k), [0, 0, 255, 255], "\(x), \(y)") }
    }

    @MainActor func testBlurPassesFallBackToSoftwareWithoutMetal() throws {
        LoomShaders.forcesSoftwarePasses = true
        defer { LoomShaders.forcesSoftwarePasses = false }
        let document = try LoomCompiler.compile(##"""
        ZStack(alignment: .topLeading) {
            Rect().fill("#ff0000").frame(width: 12, height: 16).margin(leading: 8, top: 4)
            Rect().fill("#0000ff").frame(width: 12, height: 16).margin(leading: 20, top: 4)
        }.frame(width: 48, height: 40).layerEffect("identity", passes: [["blur": [3, 1], "within": [8, 4, 24, 16], "linear": true]]).id("target")
        """##, trust: .app)
        let view = openPage(document: document, frame: CGRect(x: 0, y: 0, width: 48, height: 40), trust: .app)
        let owner = try XCTUnwrap(view.mountedLayer("target"))
        let state = try XCTUnwrap(owner.shader)
        XCTAssertTrue(state.software)
        var image: CGImage?
        let deadline = Date().addingTimeInterval(5)
        while image == nil, Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.02))
            if let contents = state.stillLayer.contents, CFGetTypeID(contents as CFTypeRef) == CGImage.typeID { image = (contents as! CGImage) }
        }
        let blurred = try XCTUnwrap(image)
        XCTAssertFalse(state.stillLayer.isHidden)
        XCTAssertTrue(state.stillLayer.superlayer === owner)
        let k = blurred.width / 48
        XCTAssertGreaterThan(k, 0)
        for (x, y) in [(0, 0), (0, 39), (3, 20)] { XCTAssertEqual(try softwareSample(blurred, x * k, y * k), [255, 0, 0, 255], "\(x), \(y)") }
        for (x, y) in [(47, 0), (47, 39), (44, 30)] { XCTAssertEqual(try softwareSample(blurred, x * k, y * k), [0, 0, 255, 255], "\(x), \(y)") }
        let seam = try softwareSample(blurred, 20 * k, 2 * k)
        XCTAssertGreaterThan(seam[0], 100)
        XCTAssertGreaterThan(seam[2], 100)

        let custom = try LoomCompiler.compile(##"Rect().fill("#fff").frame(width: 8, height: 8).layerEffect("grayscale", passes: [["blur": 2]]).id("target")"##, trust: .app)
        let unsupported = openPage(document: custom, frame: CGRect(x: 0, y: 0, width: 8, height: 8), trust: .app)
        XCTAssertNotEqual(unsupported.mountedLayer("target")?.shader?.software, true)
    }

    func testBlurWithinRepeatsTheRectangleEdgesAndLinearMixesInLight() throws {
        XCTAssertNoThrow(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["blur": [4, 2], "within": [10, 0, 20, 30], "linear": true]])"#, trust: .user))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["blur": 2, "within": [1, 2]]])"#, trust: .app))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["blur": 2, "linear": 1]])"#, trust: .app))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Rect().layerEffect("identity", passes: [["shader": "grayscale", "within": [0, 0, 1, 1]]])"#, trust: .app))

        guard LoomShaders.isAvailable, LoomShaders.shared.passBuiltins.count == 2 else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let width = 48, height = 48
        let framed = try upload({ x, y in x >= 16 && x < 32 && y >= 16 && y < 32 ? 255 : (x + y) % 2 == 0 ? 255 : 0 }, width: width, height: height)
        let clamped = try blurred(#""blur": 2, "within": [16, 16, 16, 16]"#, framed)
        func alpha(_ p: [UInt8], _ x: Int, _ y: Int) -> Int { Int(p[(y * width + x) * 4 + 3]) }
        for (x, y) in [(0, 0), (2, 24), (47, 47), (24, 45), (24, 24)] {
            XCTAssertGreaterThanOrEqual(alpha(clamped, x, y), 254, "\(x), \(y)")
        }

        let texture = try XCTUnwrap(LoomShaders.shared.makeTexture(width: width, height: height))
        var bytes = [UInt8](repeating: 255, count: width * height * 4)
        for y in 0..<height {
            for x in 0..<width where x % 2 == 1 {
                for c in 0..<3 { bytes[(y * width + x) * 4 + c] = 0 }
            }
        }
        texture.replace(region: MTLRegionMake2D(0, 0, width, height), mipmapLevel: 0, withBytes: bytes, bytesPerRow: width * 4)
        let gamma = try blurred(#""blur": 4, "edge": "extend""#, texture)
        let light = try blurred(#""blur": 4, "edge": "extend", "linear": true"#, texture)
        let centre = (24 * width + 24) * 4
        XCTAssertEqual(Int(gamma[centre]), 128, accuracy: 8)
        XCTAssertEqual(Int(light[centre]), 188, accuracy: 8)
        XCTAssertEqual(Int(light[centre + 3]), 255, accuracy: 1)
    }

    @MainActor func testAFillTakesItsPassesFromThePage() throws {
        guard LoomShaders.isAvailable, LoomShaders.shared.passBuiltins.count == 2 else { throw XCTSkip("Metal device and LoomUI shader library required") }
        var document = try LoomCompiler.compile(#"""
        shader keepSharp """
        LOOM_LAYER_EFFECT(keepSharp) { return layer.sample(position) * half(loom_arg(u, 0, 1) + loom_arg(u, 1, 0)); }
        """
        MetalView("gradient", "#FF0000", "#0000FF", passes: [["shader": "keepSharp", "args": [0.5, 7], "scale": 0.5], ["blur": [2, 3], "within": [1, 2, 4, 5], "linear": true, "edge": "extend"]])
            .frame(width: 8, height: 8).id("target")
        """#, trust: .app)
        try LoomShaderBuild.embedLibrary(&document, file: "passes.loom")
        let view = openPage(document: document, frame: CGRect(x: 0, y: 0, width: 8, height: 8), trust: .app)
        let passes = try XCTUnwrap(view.mountedLayer("target")?.shader).passes
        XCTAssertEqual(passes.map(\.name), ["keepSharp", nil])
        XCTAssertEqual([passes[0].scale, passes[0].scaleY], [0.5, 0.5])
        XCTAssertEqual([passes[1].radius, passes[1].radiusY], [2, 3])
        XCTAssertEqual(passes[1].within, SIMD4(1, 2, 4, 5))
        XCTAssertTrue(passes[1].linearLight && passes[1].extendsEdges)
    }

    @MainActor func testCustomPassReadsPreviousOutputAndSource() throws {
        guard LoomShaders.isAvailable, LoomShaders.shared.passBuiltins.count == 2 else { throw XCTSkip("Metal device and LoomUI shader library required") }
        var document = try LoomCompiler.compile(#"""
        shader keepSharp """
        LOOM_LAYER_EFFECT(keepSharp) {
            half4 blurred = layer.sample(position);
            half4 sharp = inputs.source(position);
            return max(blurred * half(loom_arg(u, 0, 1)), sharp);
        }
        """
        Rect().fill("#fff").frame(width: 32, height: 32).layerEffect("identity", passes: [["blur": 2], ["shader": "keepSharp", "args": [0.5], "scale": 0.5]]).id("target")
        """#, trust: .app)
        try LoomShaderBuild.embedLibrary(&document, file: "passes.loom")
        let width = 32, height = 32
        let page = try ShadedPage(document, width: 32, height: 32)
        XCTAssertEqual(page.state.passes.count, 2)
        XCTAssertEqual(page.state.passes[1].scale, 0.5)
        let out = bytes(try page.state.picture(over: upload({ x, _ in x >= 14 && x < 18 ? 255 : 0 }, width: width, height: height)))
        let row = height / 2
        XCTAssertGreaterThanOrEqual(out[(row * width + 15) * 4 + 3], 250)
        let side = Int(out[(row * width + 11) * 4 + 3])
        XCTAssertGreaterThan(side, 4)
        XCTAssertLessThan(side, 90)
        let untrusted = openPage(document: document, frame: CGRect(x: 0, y: 0, width: 8, height: 8), trust: .user)
        XCTAssertNil(untrusted.mountedLayer("target")?.shader)
    }

    #if DEBUG || LOOM_TEST_CLOCK
    @MainActor func testBlurRadiusAnimatesOnTheFrameClock() throws {
        guard LoomShaders.isAvailable, LoomShaders.shared.passBuiltins.count == 2 else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let document = try LoomCompiler.compile(#"""
        state r = 0
        Rect().fill("#fff").frame(width: 16, height: 16).layerEffect("identity", passes: [["blur": r]]).animation(duration: 1, curve: "linear").id("target")
        """#, trust: .app)
        let view = openPage(document: document, frame: CGRect(x: 0, y: 0, width: 16, height: 16), trust: .app, rendersInitially: false)
        let window = NSWindow(contentRect: view.frame, styleMask: .borderless, backing: .buffered, defer: false)
        _ = view.prepareScale(.init(percent: 100, backing: window.backingScaleFactor))
        window.contentView = view
        let clock = view.frameClock
        clock.useManualTime(period: 1.0 / 60)
        view.updateNow()
        let state = try XCTUnwrap(view.mountedLayer("target")?.shader)
        state.useManualTime(clock)
        clock.advanceManual(to: clock.frameTarget + clock.framePeriod)
        for _ in 0..<3 { RunLoop.main.run(until: Date().addingTimeInterval(0.02)) }
        XCTAssertGreaterThan(state.draws, 0)
        view.runtime.set("r", .int(10))
        view.updateNow()
        for _ in 0..<30 { clock.advanceManual(to: clock.frameTarget + clock.framePeriod) }
        let mid = try XCTUnwrap(state.passes.first?.radius)
        XCTAssertGreaterThan(mid, 3)
        XCTAssertLessThan(mid, 7)
        for _ in 0..<40 { clock.advanceManual(to: clock.frameTarget + clock.framePeriod) }
        XCTAssertEqual(state.passes.first?.radius, 10)
        view.runtime.set("r", .int(0))
        view.updateNow()
        clock.advanceManual(to: clock.frameTarget + clock.framePeriod)
        XCTAssertLessThan(try XCTUnwrap(state.passes.first?.radius), 10)
    }
    #endif
}
