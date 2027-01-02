import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class LinearGrayTests: XCTestCase {
    private func bytes(_ image: CGImage) throws -> [UInt8] {
        let ctx = try XCTUnwrap(CGContext(data: nil, width: image.width, height: image.height, bitsPerComponent: 8, bytesPerRow: image.width * 4, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        return [UInt8](try XCTUnwrap(ctx.makeImage()?.dataProvider?.data) as Data)
    }

    private func expected(_ p: ArraySlice<UInt8>) -> Double {
        let v = Array(p).map(Double.init), a = v[3]
        guard a > 0 else { return 0 }
        func light(_ c: Double) -> Double { let s = min(1, c / a); return s <= 0.04045 ? s / 12.92 : pow((s + 0.055) / 1.055, 2.4) }
        let y = 0.2225 * light(v[0]) + 0.7169 * light(v[1]) + 0.0606 * light(v[2])
        return (y <= 0.0031308 ? y * 12.92 : 1.055 * pow(y, 1 / 2.4) - 0.055) * a
    }

    private func assertGray(_ gray: CGImage, of source: CGImage, _ label: String = "") throws {
        let a = try bytes(gray), b = try bytes(source)
        XCTAssertEqual(a.count, b.count, label)
        var worst = 0.0
        for i in stride(from: 0, to: min(a.count, b.count), by: 4) {
            let value = expected(b[i ..< i + 4])
            for c in 0 ..< 3 { worst = max(worst, abs(Double(a[i + c]) - value)) }
            worst = max(worst, abs(Double(a[i + 3]) - Double(b[i + 3])))
        }
        XCTAssertLessThanOrEqual(worst, 1, label)
    }

    private func sample(_ side: Int = 64) throws -> CGImage {
        var pixels: [UInt8] = [], seed: UInt32 = 7
        for i in 0 ..< side * side {
            func next(_ top: Int) -> UInt8 { seed = seed &* 1664525 &+ 1013904223; return UInt8(Int(seed >> 16) % (top + 1)) }
            let a = i % 3 == 0 ? 255 : Int(next(255))
            pixels += [next(a), next(a), next(a), UInt8(a)]
        }
        let provider = try XCTUnwrap(CGDataProvider(data: Data(pixels) as CFData))
        return try XCTUnwrap(CGImage(width: side, height: side, bitsPerComponent: 8, bitsPerPixel: 32, bytesPerRow: side * 4, space: LoomRasterSpace.sRGB, bitmapInfo: CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue), provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent))
    }

    private func picture(_ view: LoomMacPageView) throws -> CGImage {
        let layer = try XCTUnwrap(view.attachmentLayer(id: "i"))
        return try XCTUnwrap(layer.contents) as! CGImage
    }

    private func stage(_ image: String, theme: LoomTheme = .light, images: LoomImageSource? = nil) throws -> LoomMacPageView {
        return try openPage("state gray = true\nstate mode = \"original\"\nVStack { \(image).id(\"i\") }", width: 100, height: 100, theme: theme, images: images, trust: .app)
    }

    func testEveryPixelFollowsTheLinearLightFormula() throws {
        let source = try sample()
        try assertGray(LoomLinearGray.image(source), of: source)
    }

    func testAThemeImageTurnsGreyAndBack() throws {
        let source = try sample()
        var theme = LoomTheme.light
        theme.images = { $0 == "art" ? source : nil }
        let view = try stage("Image(\"art\").frame(width: 32, height: 32).grayscale(linear: gray)", theme: theme)
        try assertGray(picture(view), of: source)
        set(view, "gray", .bool(false))
        XCTAssertTrue(try picture(view) === source)
        set(view, "gray", .bool(true))
        try assertGray(picture(view), of: source)
    }

    func testAHostImageTurnsGreyAndBackEvenWhenTheSourceOffersTheShownPicture() throws {
        let source = FakeImageSource(), picture = FakeImageSource.image("peer:abc")
        for keeps in [false, true] {
            source.synchronous = !keeps
            source.keepsShown = keeps
            let view = try stage("Image(\"peer:abc\").frame(width: 32, height: 32).grayscale(linear: gray)", images: source)
            if keeps { try XCTUnwrap(source.loads.last).update(picture, false) }
            try assertGray(self.picture(view), of: picture)
            set(view, "gray", .bool(false))
            if keeps { try XCTUnwrap(source.loads.last).update(picture, false) }
            XCTAssertTrue(try self.picture(view) === picture)
        }
    }

    private func named(_ name: String) throws -> CGImage {
        let art = try sample(24), image = NSImage(cgImage: art, size: NSSize(width: 24, height: 24))
        XCTAssertTrue(image.setName(name))
        addTeardownBlock { image.setName(nil) }
        return art
    }

    func testAnAssetKeepsItsOwnColoursOnlyWhenAsked() throws {
        let art = try named("Loom_Own_Colours")
        for scale in [CGFloat(1), 2] {
            let size = CGSize(width: 24, height: 24), red = CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
            let own = try bytes(XCTUnwrap(ImageLayer.resolve("Loom_Own_Colours", size: size, color: red, scale: scale, weight: nil, original: true).image))
            let filled = try bytes(XCTUnwrap(ImageLayer.resolve("Loom_Own_Colours", size: size, color: red, scale: scale, weight: nil).image))
            XCTAssertTrue(stride(from: 0, to: filled.count, by: 4).allSatisfy { filled[$0 + 1] == 0 && filled[$0 + 2] == 0 }, "the silhouette stays the default")
            XCTAssertTrue(stride(from: 0, to: own.count, by: 4).contains { own[$0 + 1] > 40 && own[$0 + 2] > 40 })
            XCTAssertEqual(stride(from: 3, to: own.count, by: 4).map { own[$0] }, stride(from: 3, to: own.count, by: 4).map { filled[$0] })
            if scale == 1 { XCTAssertLessThanOrEqual(zip(own, try bytes(art)).map { abs(Int($0) - Int($1)) }.max() ?? 255, 1) }
        }
    }

    func testBothModifiersFollowState() throws {
        _ = try named("Loom_Own_Colours_2")
        let view = try stage("Image(\"Loom_Own_Colours_2\").frame(width: 24, height: 24).color(\"#FF0000\").renderingMode(mode).grayscale(linear: gray)")
        let gray = try picture(view)
        set(view, "gray", .bool(false))
        let own = try picture(view)
        try assertGray(gray, of: own)
        set(view, "mode", .string("template"))
        let red = try bytes(picture(view))
        XCTAssertTrue(stride(from: 0, to: red.count, by: 4).allSatisfy { red[$0 + 1] == 0 && red[$0 + 2] == 0 })
        set(view, "mode", .string("original"))
        XCTAssertEqual(try bytes(picture(view)), try bytes(own))
    }
}
