import LoomCompiler
import LoomCore
import LoomCoreAnimationCA
import XCTest
@testable import LoomUI

final class InteractionProxyTests: XCTestCase {
    private func makeView(_ source: String, images: [String: CGImage] = [:]) throws -> LoomMacPageView {
        var theme = LoomTheme.light
        theme.images = { images[$0] }
        return try rendered(source, width: 120, height: 120, theme: theme)
    }

    private func pixels(_ image: CGImage) throws -> Data { try XCTUnwrap(image.dataProvider?.data) as Data }

    private func reference(_ view: LoomMacPageView, _ id: String, scale: CGFloat) throws -> CGImage {
        let frame = view.rect(of: try XCTUnwrap(view.element(id: id)))
        let width = Int((frame.width * scale).rounded(.up)), height = Int((frame.height * scale).rounded(.up))
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: LoomBitmap.rowBytes(width),
                                              space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue))
        context.scaleBy(x: scale, y: scale)
        context.translateBy(x: 0, y: frame.height)
        context.scaleBy(x: 1, y: -1)
        context.translateBy(x: -frame.minX, y: -frame.minY)
        try XCTUnwrap(view.layer).render(in: context)
        return try XCTUnwrap(context.makeImage())
    }

    private let card = """
    VStack(spacing: 3) {
        Rect().frame(width: 31.3, height: 9.7).background(.red).id("bar")
        HStack(spacing: 2) { Text("Ag").font(size: 13); Rect().frame(width: 11, height: 7).background(.accent).cornerRadius(3) }.padding(4.3).background(.blue).cornerRadius(5).id("card")
    }
    """

    func testASnapshotDrawsTheElementPixelForPixel() throws {
        let view = try makeView(card)
        for id in ["bar", "card"] {
            let image = try XCTUnwrap(view.snapshot(id: id))
            let expected = try reference(view, id, scale: 2)
            XCTAssertEqual([image.width, image.height], [expected.width, expected.height], id)
            XCTAssertEqual(try pixels(image), try pixels(expected), id)
            XCTAssertTrue(try pixels(image).contains { $0 != 0 }, id)
        }
        XCTAssertNil(view.snapshot(id: "missing"))
    }

    func testAHiddenElementIsDrawnAndStaysHidden() throws {
        let view = try makeView(card), layer = try XCTUnwrap(view.attachmentLayer(id: "card"))
        let shown = try pixels(XCTUnwrap(view.snapshot(id: "card")))
        view.setInteractionHidden(true, id: "card")
        XCTAssertTrue(layer.isHidden)
        XCTAssertEqual(try pixels(XCTUnwrap(view.snapshot(id: "card"))), shown)
        XCTAssertTrue(layer.isHidden)
        view.setInteractionHidden(false, id: "card")
        XCTAssertFalse(layer.isHidden)
    }

    func testReleaseRestoresTheLayerAfterItsElementLeaves() throws {
        let view = try makeView("state shown = true\nVStack { if shown { Rect().frame(width: 40, height: 20).background(.red).id(\"tile\") } }")
        let layer = try XCTUnwrap(view.attachmentLayers(id: "tile").first)
        view.setInteractionHidden(true, id: "tile")
        XCTAssertTrue(layer.isHidden)
        set(view, "shown", .bool(false))
        view.setInteractionHidden(false, id: "tile")
        XCTAssertFalse(layer.isHidden)
    }

    func testAProtectedElementGivesNoPicture() throws {
        let view = try makeView("VStack(spacing: 0) { VStack { Rect().frame(width: 30, height: 10).background(.red).id(\"inside\") }.preventsCapture().id(\"secret\"); Rect().frame(width: 30, height: 10).background(.red).id(\"open\") }")
        XCTAssertNil(view.snapshot(id: "secret"))
        XCTAssertNil(view.snapshot(id: "inside"))
        XCTAssertNotNil(view.snapshot(id: "open"))
    }

    func testAPictureIsItsOwnSnapshot() throws {
        let picture = try XCTUnwrap(LoomRaster.image(in: CGRect(x: 0, y: 0, width: 8, height: 8), scale: 1) { context in
            context.setFillColor(CGColor(gray: 1, alpha: 1))
            context.fill(CGRect(x: 0, y: 0, width: 8, height: 8))
        })
        let view = try makeView("VStack { Image(\"photo\").frame(width: 40, height: 40).id(\"photo\") }", images: ["photo": picture])
        XCTAssertTrue(view.snapshot(id: "photo") === picture)
        let proxy = try XCTUnwrap(view.interactionView(id: "photo") as? LoomInteractionView)
        proxy.capturesSnapshot = false
        XCTAssertNil(proxy.elementSnapshot)
        proxy.capturesSnapshot = true
        XCTAssertTrue(view.interactionView(id: "photo") === proxy)
        XCTAssertTrue(proxy.elementSnapshot === picture)
    }

    func testAProxyHoldsItsElementWhileItIsHiddenOrTransparent() throws {
        let view = try makeView(card), layer = try XCTUnwrap(view.attachmentLayer(id: "card"))
        let proxy = try XCTUnwrap(view.interactionView(id: "card") as? LoomInteractionView)
        XCTAssertFalse(proxy.isHeld)
        proxy.isHidden = true
        XCTAssertTrue(proxy.isHeld)
        XCTAssertTrue(layer.isHidden)
        proxy.layer?.opacity = 0
        proxy.isHidden = false
        XCTAssertTrue(proxy.isHeld)
        proxy.layer?.opacity = 0.5
        XCTAssertFalse(proxy.isHeld)
        XCTAssertFalse(layer.isHidden)
        proxy.detach()
        proxy.isHidden = true
        XCTAssertFalse(proxy.isHeld)
        XCTAssertFalse(layer.isHidden)
    }

    func testAProxyIsPlacedOverItsElementAndCopiesItsPicture() throws {
        let view = try makeView(card)
        let proxy = try XCTUnwrap(view.interactionView(id: "card") as? LoomInteractionView)
        XCTAssertTrue(proxy.superview === view)
        XCTAssertEqual(proxy.frame, view.rect(of: try XCTUnwrap(view.element(id: "card"))))
        XCTAssertEqual(proxy.layer?.cornerRadius, 5)
        XCTAssertNil(proxy.hitTest(.zero))
        let copy = try XCTUnwrap((proxy.copy() as? LoomHost)?.hostLayer)
        XCTAssertEqual(copy.cornerRadius, 5)
        XCTAssertEqual(copy.contentsGravity, .resize)
        XCTAssertTrue(copy.masksToBounds)
        XCTAssertNotNil(copy.contents)
    }
}
