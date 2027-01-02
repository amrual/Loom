import AppKit
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class ElementBackingTests: XCTestCase {
    private func view(_ source: String) throws -> LoomMacPageView {
        return try rendered(source, width: 60, height: 40)
    }

    private func pixel(_ image: CGImage, _ x: Int, _ y: Int) throws -> [UInt8] {
        var bytes = [UInt8](repeating: 0, count: 4)
        let context = try XCTUnwrap(CGContext(data: &bytes, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: XCTUnwrap(image.colorSpace), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(image, in: CGRect(x: -x, y: y + 1 - image.height, width: image.width, height: image.height))
        return bytes
    }

    func testAnElementHasItsOwnPictureAndCanBeHidden() throws {
        for card in ["", ".cornerRadius(1)"] {
            let view = try view("state color = \"#ff0000\" on paint(next) { color = next } HStack(spacing: 0) { Rect().fill(\"#0000ff\").frame(width: 20, height: 40) VStack(spacing: 0) { Rect().fill(color).frame(width: 10, height: 5) Rect().fill(\"#00ff00\").frame(width: 10, height: 5) }\(card).id(\"part\") }")
            let backing = view.attachmentLayers(id: "part")
            XCTAssertFalse(backing.isEmpty)
            let picture = try XCTUnwrap(view.snapshot(id: "part", scale: 2))
            XCTAssertEqual([picture.width, picture.height], [20, 20])
            XCTAssertGreaterThan(try pixel(picture, 10, 4)[0], 200)
            XCTAssertGreaterThan(try pixel(picture, 10, 15)[1], 200)
            for scale: CGFloat in [0, -1, .infinity, .nan, 100_000] { XCTAssertNil(view.snapshot(id: "part", scale: scale)) }
            func keys(_ layer: CALayer) -> Set<String> {
                let own = Set((layer.animationKeys() ?? []).filter { $0.hasPrefix("loom.elementBacking.") })
                return (layer.sublayers ?? []).reduce(own) { $0.union(keys($1)) }
            }
            LoomLayerConceal.hide(backing, key: "loom.elementBacking.first")
            LoomLayerConceal.hide(backing, key: "loom.elementBacking.first")
            let root = try XCTUnwrap(view.layer), kept = keys(root)
            XCTAssertEqual(kept.count, 1)
            LoomLayerConceal.hide(backing, key: "loom.elementBacking.second")
            XCTAssertEqual(keys(root).count, 2)
            LoomLayerConceal.show(backing, key: "loom.elementBacking.second")
            XCTAssertEqual(keys(root), kept)
            LoomLayerConceal.show(backing, key: "loom.elementBacking.first")
            LoomLayerConceal.show(backing, key: "loom.elementBacking.first")
            XCTAssertTrue(keys(root).isEmpty)
            view.setInteractionHidden(true, id: "part")
            XCTAssertTrue(backing.allSatisfy(\.isHidden))
            view.setInteractionHidden(false, id: "part")
            XCTAssertFalse(backing.contains(where: \.isHidden))
            XCTAssertTrue(view.handle("paint", [.string("#0000ff")]))
            view.updateNow()
            XCTAssertFalse(view.attachmentLayers(id: "part").isEmpty)
            let updated = try XCTUnwrap(view.snapshot(id: "part", scale: 2))
            XCTAssertGreaterThan(try pixel(updated, 10, 4)[2], 200)
            XCTAssertGreaterThan(try pixel(updated, 10, 15)[1], 200)
        }
    }

    func testDetachedLayerLosesOnlyItsBackingAnimation() throws {
        let view = try view("Rect().fill(.accent).frame(width: 10, height: 10).id(\"part\")")
        let layer = try XCTUnwrap(view.attachmentLayers(id: "part").first)
        LoomLayerConceal.hide([layer], key: "loom.elementBacking.first")
        LoomLayerConceal.hide([layer], key: "loom.elementBacking.second")
        layer.removeFromSuperlayer()
        XCTAssertNil(layer.superlayer)
        LoomLayerConceal.show([layer], key: "loom.elementBacking.first")
        XCTAssertEqual((layer.animationKeys() ?? []).filter { $0.hasPrefix("loom.elementBacking.") }.count, 1)
        LoomLayerConceal.show([layer], key: "loom.elementBacking.second")
        XCTAssertFalse((layer.animationKeys() ?? []).contains { $0.hasPrefix("loom.elementBacking.") })
    }

    func testAnElementThatLeftIsNotAttached() throws {
        let view = try view("state shown = true on leave() { shown = false } VStack { if shown { Rect().fill(.accent).frame(width: 10, height: 10).id(\"part\") } }")
        XCTAssertFalse(view.attachmentLayers(id: "part").isEmpty)
        view.handle("leave")
        view.updateNow()
        XCTAssertTrue(view.attachmentLayers(id: "part").isEmpty)
    }

    func testAnElementShowsAndHidesTheViewsHostedInside() throws {
        let native = NSView(frame: .zero), window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 60, height: 40), styleMask: .borderless, backing: .buffered, defer: false)
        native.wantsLayer = true
        native.layer?.backgroundColor = CGColor(red: 1, green: 0, blue: 0, alpha: 1)
        let control = LoomHostedControl(native)
        let view = openPage(document: try LoomCompiler.compile("VStack(spacing: 0) { Media(\"card\").id(\"media\").frame(width: 60, height: 20) Rect().fill(\"#00ff00\").frame(width: 60, height: 20) }.id(\"row\")"),
                            context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 60, height: 40), trust: .app, rendersInitially: false)
        view.media = { _, _ in control }
        window.contentView = view
        view.updateNow()
        window.displayIfNeeded()
        CATransaction.flush()
        XCTAssertTrue(native.isDescendant(of: view))
        let layer = try XCTUnwrap(native.layer)
        XCTAssertNotNil(layer.superlayer)
        func isHidden() -> Bool { (layer.animationKeys() ?? []).contains { $0.hasPrefix("loom.elementBacking.") } }
        let plain = view.attachmentLayers(id: "row"), whole = plain + [layer]
        XCTAssertFalse(plain.isEmpty)
        LoomLayerConceal.hide(plain, key: "loom.elementBacking.row")
        XCTAssertFalse(isHidden())
        LoomLayerConceal.show(plain, key: "loom.elementBacking.row")
        let frame = try XCTUnwrap(view.pageRect(id: "row")).intersection(view.bounds)
        XCTAssertEqual(frame, CGRect(x: 0, y: 0, width: 60, height: 40))
        let shown = try XCTUnwrap(LoomLayerSnapshot.image(of: whole, in: frame, relativeTo: XCTUnwrap(view.layer), scale: view.text.scale))
        let scale = shown.height / 40
        XCTAssertGreaterThan(try pixel(shown, 10, 10 * scale)[0], 200)
        XCTAssertGreaterThan(try pixel(shown, 10, 30 * scale)[1], 200)
        LoomLayerConceal.hide(whole, key: "loom.elementBacking.row", safety: 4)
        XCTAssertTrue(isHidden())
        LoomLayerConceal.show(whole, key: "loom.elementBacking.row")
        XCTAssertFalse(isHidden())

        XCTAssertTrue(view.nativeView(id: "media") === native)
        LoomLayerConceal.hide(whole, key: "loom.elementBacking.row")
        LoomLayerConceal.hide([layer], key: "loom.elementBacking.media", safety: 4)
        LoomLayerConceal.hide([layer], key: "loom.elementBacking.media", safety: 1)
        let hides = (layer.animationKeys() ?? []).filter { $0.hasPrefix("loom.elementBacking.") }.compactMap { layer.animation(forKey: $0) }
        XCTAssertEqual(hides.count, 2)
        XCTAssertEqual(hides.filter(\.isRemovedOnCompletion).map(\.duration), [4])
        LoomLayerConceal.show([layer], key: "loom.elementBacking.media")
        XCTAssertTrue(isHidden())
        LoomLayerConceal.show(whole, key: "loom.elementBacking.row")
        XCTAssertFalse(isHidden())
    }
}
