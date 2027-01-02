import LoomApp; import LoomCore
@testable import LoomUI
import XCTest

final class PortableImageSourceTests: XCTestCase {
    private final class Source: LoomImageSource {
        var image: LoomPixelImage?
        var media: LoomInlineMedia?
        var pending = false
        var cancellations = 0
        var loads: [String] = []
        var transforms: [LoomImageOptions] = []

        func handles(_ name: String) -> Bool { name.hasPrefix("peer:") }
        func appliesTransforms(_ name: String) -> Bool { name == "peer:round" }
        func inlineMedia(_ id: String, size: CGSize, tint: LoomColor) -> LoomInlineMedia? { media }

        func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (LoomPixelImage?, Bool) -> Void) -> LoomImageRequest? {
            loads.append(name)
            update(image, false)
            guard pending else { return nil }
            return LoomImageRequest { self.cancellations += 1 }
        }

        func loadImage(_ name: String, size: CGSize, scale: CGFloat, options: LoomImageOptions, update: @escaping (LoomPixelImage?, Bool) -> Void) -> LoomImageRequest? {
            transforms.append(options)
            return loadImage(name, size: size, scale: scale, update: update)
        }
    }

    func testARequestCancelsOnce() {
        var cancellations = 0
        do {
            let request = LoomImageRequest { cancellations += 1 }
            request.cancel()
            request.cancel()
        }
        XCTAssertEqual(cancellations, 1)
    }

    func testSizingSkipsUnknownNamesAndCancelsPendingRequests() {
        let source = Source()
        source.pending = true
        XCTAssertNil(source.imageSize("unknown", scale: 2))
        XCTAssertNil(source.imageSize("peer:photo", scale: 2))
        XCTAssertEqual(source.loads, ["peer:photo"])
        XCTAssertEqual(source.cancellations, 1)
    }

    func testOnlyTransformingSourcesReceiveOptions() {
        let source = Source()
        let store = LoomPickedImages(fallback: source)
        let options = LoomImageOptions(radius: 3, contentMode: "fit", blur: 2)
        XCTAssertTrue(options.hasCorners)
        XCTAssertEqual(options, LoomImageOptions(contentMode: "fit", topLeft: 3, topRight: 3, bottomLeft: 3, bottomRight: 3, blur: 2))
        for name in ["peer:plain", "peer:round", "picked:missing"] {
            _ = store.loadImage(name, size: .zero, scale: 2, options: options) { _, _ in }
        }
        XCTAssertEqual(source.loads, ["peer:plain", "peer:round"])
        XCTAssertEqual(source.transforms, [options])
    }

    #if !canImport(CoreGraphics)
    func testPickedStoreForwardsInlinePlaybackToItsSource() throws {
        final class Playback: LoomInlineMedia {
            var playable = false
            func setPlayable(_ playable: Bool) { self.playable = playable }
        }
        let source = Source()
        let playback = Playback()
        source.media = playback
        let store = LoomPickedImages(fallback: source)
        let media = try XCTUnwrap(store.inlineMedia("sticker", size: CGSize(width: 24, height: 24), tint: .black))
        media.setPlayable(true)
        XCTAssertTrue(playback.playable)
        media.setPlayable(false)
        XCTAssertFalse(playback.playable)
    }

    func testPortablePixelsRetainIdentityAndScaleOnlyOnSynchronousDelivery() throws {
        let image = try XCTUnwrap(LoomPixelImage(width: 6, height: 4, bytesPerRow: 24, pixels: [UInt8](repeating: 0, count: 96)))
        let source = Source()
        source.image = image
        let store = LoomPickedImages(limit: 1, fallback: source)
        let expired = store.add(image)
        let current = store.add(image)
        XCTAssertNotEqual(current, expired)
        XCTAssertEqual(store.count, 1)
        XCTAssertNil(store.imageSize(expired, scale: 2))
        XCTAssertEqual(store.imageSize(current, scale: 0.5), CGSize(width: 6, height: 4))
        XCTAssertEqual(store.imageSize(current, scale: 2), CGSize(width: 3, height: 2))
        var delivered: [String] = []
        for name in [expired, current] {
            XCTAssertNil(store.loadImage(name, size: .zero, scale: 2) { pixel, animated in
                XCTAssertFalse(animated)
                if name == expired { XCTAssertNil(pixel) } else { XCTAssertTrue(pixel === image) }
                delivered.append(name)
            })
        }
        XCTAssertEqual(delivered, [expired, current])
        XCTAssertTrue(source.loads.isEmpty)
        XCTAssertEqual(store.imageSize("peer:photo", scale: 2), CGSize(width: 3, height: 2))
        source.pending = true
        XCTAssertNil(store.imageSize("peer:photo", scale: 2))
        XCTAssertEqual(source.cancellations, 1)
    }
    #endif
}
