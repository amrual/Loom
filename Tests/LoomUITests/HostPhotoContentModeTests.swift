import AppKit
import LoomCompiler
import LoomCore
@_spi(LoomTools) @testable import LoomUI
import XCTest

final class HostPhotoContentModeTests: XCTestCase {
    func testPickedWidePhotoFillsItsSquareAndCanReturnToFit() throws {
        let photo = try makePhoto()
        let picked = LoomPickedImages()
        let view = try makeView(picked, name: picked.add(photo))
        let image = try layer(in: view)
        XCTAssertEqual(image.contentsGravity, .resizeAspect)
        XCTAssertFalse(image.masksToBounds)
        XCTAssertFalse(try photoCoversTop(of: view))

        view.runtime.set("mode", .string("fill"))
        view.updateNow()
        XCTAssertTrue(try layer(in: view) === image)
        XCTAssertEqual(image.contentsGravity, .resizeAspectFill)
        XCTAssertTrue(image.masksToBounds)
        XCTAssertTrue(try photoCoversTop(of: view))
        XCTAssertTrue((image.contents as AnyObject) === photo)

        view.runtime.set("mode", .string("center"))
        view.updateNow()
        XCTAssertEqual(image.contentsGravity, .center)
        XCTAssertTrue(image.masksToBounds)
        XCTAssertFalse(try photoCoversTop(of: view))

        view.runtime.set("mode", .string("stretch"))
        view.updateNow()
        XCTAssertEqual(image.contentsGravity, .resize)
        XCTAssertFalse(image.masksToBounds)
        XCTAssertTrue(try photoCoversTop(of: view))

        view.runtime.set("mode", .string("fit"))
        view.updateNow()
        XCTAssertEqual(image.contentsGravity, .resizeAspect)
        XCTAssertFalse(image.masksToBounds)
        XCTAssertFalse(try photoCoversTop(of: view))
    }

    func testSourceThatBakesTransformsReceivesTheModeAndStretchesItsPreparedImage() throws {
        let source = BakedSource(image: try makePhoto())
        let view = try makeView(source, name: "photo:baked")
        let image = try layer(in: view)
        XCTAssertEqual(source.modes.last, "fit")
        XCTAssertEqual(image.contentsGravity, .resize)
        XCTAssertFalse(image.masksToBounds)

        view.runtime.set("mode", .string("fill"))
        view.updateNow()
        XCTAssertEqual(source.modes.last, "fill")
        XCTAssertEqual(image.contentsGravity, .resize)
        XCTAssertFalse(image.masksToBounds)
    }

    private func makePhoto() throws -> CGImage {
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
        let context = try XCTUnwrap(CGContext(data: nil, width: 40, height: 20, bitsPerComponent: 8, bytesPerRow: 0,
                                              space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: 40, height: 20))
        return try XCTUnwrap(context.makeImage())
    }

    private func makeView(_ source: LoomImageSource, name: String) throws -> LoomMacPageView {
        let document = try LoomCompiler.compile("""
        state photo = ""
        state mode = "fit"
        ZStack {
            Rect().fill("#0000FF").frame(width: 80, height: 80)
            Image(photo).contentMode(mode).frame(width: 80, height: 80).id("image")
        }.frame(width: 80, height: 80)
        """)
        return openPage(document: document, initialState: ["photo": .string(name)],
                            frame: NSRect(x: 0, y: 0, width: 80, height: 80), images: source)
    }

    private func layer(in view: LoomMacPageView) throws -> CALayer {
        try XCTUnwrap(view.attachmentLayer(id: "image"))
    }

    private func photoCoversTop(of view: LoomMacPageView) throws -> Bool {
        let snapshot = try XCTUnwrap(view.snapshotImage(scale: 1))
        let color = try XCTUnwrap(NSBitmapImageRep(cgImage: snapshot).colorAt(x: 40, y: 8)?.usingColorSpace(.sRGB))
        return color.redComponent > 0.9 && color.blueComponent < 0.1
    }

    private final class BakedSource: LoomImageSource {
        let image: CGImage
        var modes: [String] = []

        init(image: CGImage) { self.image = image }

        func handles(_ name: String) -> Bool { name == "photo:baked" }

        func appliesTransforms(_ name: String) -> Bool { handles(name) }

        func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (CGImage?, Bool) -> Void) -> LoomImageRequest? {
            nil
        }

        func loadImage(_ name: String, size: CGSize, scale: CGFloat, options: LoomImageOptions,
                       update: @escaping (CGImage?, Bool) -> Void) -> LoomImageRequest? {
            modes.append(options.contentMode)
            update(image, false)
            return nil
        }
    }
}
