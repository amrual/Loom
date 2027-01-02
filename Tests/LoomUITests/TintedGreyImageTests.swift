import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TintedGreyImageTests: XCTestCase {
    private func drawn(_ image: CGImage) throws -> CGImage {
        let ctx = try XCTUnwrap(LoomRasterSpace.context(width: image.width, height: image.height))
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: image.width, height: image.height))
        return try XCTUnwrap(ctx.makeImage())
    }

    private func bytes(_ image: CGImage) throws -> [UInt8] { [UInt8](try XCTUnwrap(drawn(image).dataProvider?.data) as Data) }

    private func grey(alpha: Bool) throws -> CGImage {
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.genericGrayGamma2_2)), side = 16
        let info = alpha ? CGImageAlphaInfo.premultipliedLast : .none
        let data = (0 ..< side * side).flatMap { i -> [UInt8] in alpha ? [0, UInt8(i % 256)] : [UInt8(i % 256)] }
        let provider = try XCTUnwrap(CGDataProvider(data: Data(data) as CFData)), channels = alpha ? 2 : 1
        return try XCTUnwrap(CGImage(width: side, height: side, bitsPerComponent: 8, bitsPerPixel: 8 * channels, bytesPerRow: side * channels, space: space, bitmapInfo: CGBitmapInfo(rawValue: info.rawValue), provider: provider, decode: nil, shouldInterpolate: false, intent: .defaultIntent))
    }

    private var shownCount = 0

    private func shown(_ image: CGImage, hosted: Bool, tint: String?) throws -> CGImage {
        shownCount += 1
        let name = "one:art\(shownCount)"
        let source = OneImage(image)
        var theme = LoomTheme.light
        if !hosted { theme.images = { $0 == name ? image : nil } }
        let view = openPage(document: try LoomCompiler.compile("VStack { Image(\"\(name)\").frame(width: 16, height: 16)\(tint ?? "").id(\"i\") }"), theme: theme, frame: NSRect(x: 0, y: 0, width: 40, height: 40), images: hosted ? source : nil, trust: .app)
        view.updateNow()
        return try XCTUnwrap(view.attachmentLayer(id: "i")?.contents) as! CGImage
    }

    func testGreyImagesTakeTheTintOnlyWhenAsked() throws {
        let plain = ".tint(\"#ff0000\")", asked = ".tint(\"#ff0000\", opacity: 1, grey: true)"
        for alpha in [true, false] {
            let grey = try grey(alpha: alpha), rgb = try drawn(grey)
            for hosted in [true, false] {
                let label = "alpha \(alpha) hosted \(hosted)"
                let a = try bytes(shown(grey, hosted: hosted, tint: asked)), b = try bytes(shown(rgb, hosted: hosted, tint: plain))
                XCTAssertEqual(a, b, label)
                XCTAssertTrue(stride(from: 0, to: a.count, by: 4).contains { a[$0 + 2] > 200 }, label)
                XCTAssertTrue(stride(from: 0, to: a.count, by: 4).allSatisfy { a[$0] == 0 && a[$0 + 1] == 0 }, label)
                XCTAssertEqual(try bytes(shown(rgb, hosted: hosted, tint: asked)), b, "grey: changes nothing for an RGB image")
                for tint in [nil, plain, ".tint(\"#ff0000\", grey: false)"] {
                    XCTAssertTrue(try shown(grey, hosted: hosted, tint: tint) === grey, "without grey: true a grey image is drawn as delivered, \(tint ?? "untinted")")
                }
            }
        }
    }
}

private final class OneImage: LoomImageSource {
    let image: CGImage
    init(_ image: CGImage) { self.image = image }
    func handles(_ name: String) -> Bool { name.hasPrefix("one:art") }
    func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (CGImage?, Bool) -> Void) -> LoomImageRequest? {
        update(image, false)
        return nil
    }
}
