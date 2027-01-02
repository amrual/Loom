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

final class PageInteractionTests: LoomUITestCase {
    func testMorphRadiiAndClipping() throws {
        let page = try hostedPage(Self.fixture("interaction-proxy-takes-the-element-corner-radius-only-with-morph-radius"))
        let ids = ["glass", "rounded", "bare", "capped", "clipped", "square"]
        XCTAssertEqual(ids.map { page.interactionView(id: $0)?.layer?.cornerRadius }, [18, 8, 12.5, 10, 6, 0])
        let plain = try hostedPage(Self.fixture("interaction-proxy-without-morph-radius-keeps-the-clipped-layer-radius"))
        XCTAssertEqual(["glass", "rounded", "clipped", "picture"].map { plain.interactionView(id: $0)?.layer?.cornerRadius }, [0, 8, 6, 10])
    }

    func testProxyFollowsItsElementAndCopiesUpright() throws {
        let page = try hostedPage(Self.fixture("interaction-source"))
        let proxy = try XCTUnwrap(page.interactionView(id: "thumb"))
        XCTAssertTrue(proxy.superview === page)
        XCTAssertNil(proxy.hitTest(CGPoint(x: proxy.frame.midX, y: proxy.frame.midY)))
        XCTAssertEqual(proxy.frame, page.pageRect(id: "thumb"))
        let copy = try XCTUnwrap((proxy.copy() as? LoomHost)?.hostLayer)
        XCTAssertEqual(copy.frame.size, proxy.frame.size)
        let contents = try XCTUnwrap(copy.contents)
        XCTAssertEqual(CFGetTypeID(contents as CFTypeRef), CGImage.typeID)
        let image = contents as! CGImage
        let data = pixels(image)
        let top = (2 * image.width + 4) * 4
        let bottom = ((image.height - 3) * image.width + 4) * 4
        XCTAssertGreaterThan(data[top], 200)
        XCTAssertLessThan(data[top + 1], 120)
        XCTAssertGreaterThan(data[bottom + 1], 120)
        XCTAssertLessThan(data[bottom], 120)
        set(page, "shift", .int(15))
        XCTAssertTrue(page.interactionView(id: "thumb") === proxy)
        XCTAssertEqual(proxy.frame, page.pageRect(id: "thumb"))
        XCTAssertEqual(proxy.frame.minY, 35)
        XCTAssertNil(page.interactionView(id: "missing"))
    }

    func testOnlyAnUnheldMissingTileIsPruned() throws {
        for hold in ["lookup", "creation", "hidden", "opacity", "transition"] {
            let page = try hostedPage(Self.fixture("interaction-conditional-source"))
            let tile = try XCTUnwrap(page.interactionView(id: "tile") as? LoomInteractionView)
            let anchor = try XCTUnwrap(page.interactionView(id: "anchor"))
            set(page, "shown", .bool(true))
            XCTAssertTrue(page.interactionView(id: "tile") === tile)
            XCTAssertTrue(page.interactionView(id: "anchor") === anchor)
            XCTAssertEqual(page.proxies.count, 2)
            if hold == "hidden" { tile.isHidden = true }
            if hold == "opacity" { tile.layer?.opacity = 0 }
            if hold == "transition" { page.setInteractionHidden(true, id: "tile") }
            set(page, "shown", .bool(false))
            XCTAssertTrue(page.proxies["tile"] === tile)
            XCTAssertTrue(tile.superview === page)
            if hold == "lookup" || hold == "transition" { XCTAssertNil(page.interactionView(id: "tile")) }
            if hold == "creation" || hold == "opacity" { _ = page.interactionView(id: "extra") }
            if hold == "creation" { XCTAssertEqual(Set(page.proxies.keys), ["anchor", "extra"]) }
            if hold == "hidden" || hold == "opacity" || hold == "transition" {
                _ = page.interactionView(id: "anchor")
                XCTAssertTrue(page.proxies["tile"] === tile)
                XCTAssertTrue(tile.superview === page)
                if hold == "hidden" {
                    tile.isHidden = false
                    _ = page.interactionView(id: "extra")
                } else if hold == "opacity" {
                    tile.layer?.opacity = 1
                    XCTAssertNil(page.interactionView(id: "tile"))
                } else {
                    page.setInteractionHidden(false, id: "tile")
                }
            }
            XCTAssertNil(page.proxies["tile"], hold)
            XCTAssertNil(tile.superview, hold)
            XCTAssertNil(tile.host, hold)
            XCTAssertTrue(page.proxies["anchor"] === anchor)
            XCTAssertTrue(anchor.superview === page)
            XCTAssertNil(tile.elementSnapshot)
            _ = tile.copy()
            tile.isHidden = true
            tile.isHidden = false
            tile.layer?.opacity = 0
            tile.layer?.opacity = 1
            XCTAssertTrue(page.concealed.isEmpty)
            set(page, "shown", .bool(true))
            let fresh = try XCTUnwrap(page.interactionView(id: "tile"))
            XCTAssertFalse(fresh === tile, hold)
            XCTAssertTrue(fresh.superview === page)
        }
    }

    func testRetiredRowReusesItsProxy() throws {
        let view = try hostedPage("""
        state rows = map(range(200), i => ["id": i + 1])
        ScrollView {
            List { for r in rows key r.id { Text("Row \\(r.id)").frame(height: 30).fillWidth().id("r-\\(r.id)") } }
        }.id("s")
        """)
        let proxy = try XCTUnwrap(view.interactionView(id: "r-1"))
        view.scroll(try XCTUnwrap(view.firstScroll()), by: 150 * 30)
        XCTAssertNotNil(view.element(id: "r-151"))
        let deadline = Date().addingTimeInterval(5)
        while view.element(id: "r-1") != nil, Date() < deadline { RunLoop.main.run(until: Date().addingTimeInterval(0.01)) }
        XCTAssertNil(view.element(id: "r-1"))
        XCTAssertTrue(view.proxies["r-1"] === proxy)
        view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: 0)
        XCTAssertTrue(view.interactionView(id: "r-1") === proxy)
        XCTAssertTrue(proxy.superview === view)
    }

    func testLayerlessCopyKeepsSquareCorners() throws {
        let page = try hostedPage(Self.fixture("interaction-copy-of-layerless-stack-keeps-square-corners"))
        let thumb = try XCTUnwrap(page.element(id: "thumb"))
        XCTAssertEqual(thumb.style.cornerRadius, 12)
        let copy = try XCTUnwrap((page.interactionView(id: "thumb")?.copy() as? LoomHost)?.hostLayer)
        XCTAssertNotNil(copy.contents)
        XCTAssertEqual(copy.cornerRadius, 0)
    }

    func testHiddenPictureFollowsLayoutUntilShown() throws {
        let images = FakeImageSource()
        let page = try shown(openPage(Self.fixture("interaction-hidden-element-stays-hidden-across-updates-until-shown"), width: 300, height: 400, images: images))
        defer { _ = images }
        page.setInteractionHidden(true, id: "thumb")
        XCTAssertEqual(page.attachmentLayer(id: "thumb")?.isHidden, true)
        let proxy = try XCTUnwrap(page.interactionView(id: "thumb") as? LoomInteractionView)
        XCTAssertTrue(proxy.elementSnapshot === FakeImageSource.image("peer:7"))
        set(page, "shift", .int(5))
        XCTAssertEqual(page.attachmentLayer(id: "thumb")?.isHidden, true)
        XCTAssertEqual(page.interactionView(id: "thumb")?.frame, page.pageRect(id: "thumb"))
        page.setInteractionHidden(false, id: "thumb")
        XCTAssertEqual(page.attachmentLayer(id: "thumb")?.isHidden, false)
        XCTAssertTrue(page.proxies.isEmpty)
    }
}
