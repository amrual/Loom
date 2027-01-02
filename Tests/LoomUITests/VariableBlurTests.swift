import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class VariableBlurTests: XCTestCase {
    private func render(_ source: String) throws -> (LoomMacPageView, NSWindow) {
        let view = try openPage(source, width: 300, height: 300, encoded: true)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        return (view, window)
    }

    private func layer(_ view: LoomMacPageView, id: String) throws -> LoomLayer { try XCTUnwrap(view.mountedLayer(id)) }

    private func alpha(_ image: CGImage, row: Int) -> CGFloat {
        var pixel = [UInt8](repeating: 0, count: 4)
        let ctx = CGContext(data: &pixel, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(image, in: CGRect(x: 0, y: -CGFloat(image.height - 1 - row), width: CGFloat(image.width), height: CGFloat(image.height)))
        return CGFloat(pixel[3]) / 255
    }

    func testMaskIsSolidThenFadesOverTheEdge() throws {
        let image = try XCTUnwrap(LoomVariableBlur.maskImage(height: 100, edgeSize: 40, fade: .bottom, maskHeight: 100, pixelWidth: 1, pixelHeight: 100))
        XCTAssertEqual(image.height, 100)
        XCTAssertEqual(alpha(image, row: 0), 1, accuracy: 0.01)
        XCTAssertEqual(alpha(image, row: 59), 1, accuracy: 0.01)
        XCTAssertLessThan(alpha(image, row: 99), 0.05)
        let up = try XCTUnwrap(LoomVariableBlur.maskImage(height: 100, edgeSize: 40, fade: .top, maskHeight: 100, pixelWidth: 1, pixelHeight: 100))
        XCTAssertLessThan(alpha(up, row: 0), 0.05)
        XCTAssertEqual(alpha(up, row: 99), 1, accuracy: 0.01)
    }

    func testMaskHeightIsCappedLikeEdgeEffectView() throws {
        let image = try XCTUnwrap(LoomVariableBlur.maskImage(height: 5000, edgeSize: 60, fade: .bottom, maskHeight: 2048, pixelWidth: 2, pixelHeight: 4096))
        XCTAssertEqual(image.height, 4096)
        XCTAssertEqual(alpha(image, row: 0), 1, accuracy: 0.01)
        XCTAssertLessThan(alpha(image, row: image.height - 1), 0.05)
    }

    func testBackdropMaterialHostsOneVariableBlurLayer() throws {
        let (view, window) = try render("""
        ZStack {
            Rect().frame(width: 200, height: 120).backdrop(material: "variableBlur", blur: 1, fade: "bottom", edgeSize: 80).id("edge")
        }
        """)
        let host = try layer(view, id: "edge")
        let blurs = (host.sublayers ?? []).filter { $0.name == LoomVariableBlur.layerName }
        if NSClassFromString("CABackdropLayer") != nil {
            XCTAssertEqual(blurs.count, 1)
            XCTAssertEqual(blurs.first?.bounds.size, CGSize(width: 200, height: 120))
            XCTAssertNil(host.backgroundFilters?.first)
        }
        _ = window
    }

    func testDisplacedBackdropReadsItsChildrenAsTheMap() throws {
        guard LoomBackdropDisplacement(delegate: LoomActionlessDelegate.shared) != nil else { throw XCTSkip("this system has no displacement filter") }
        let (view, window) = try render("""
        state on = true
        state amount = 40
        state maps = 1
        on lens(shown, strength, count) {
            on = shown
            amount = strength
            maps = count
        }
        ZStack {
            ZStack {
                for i in range(maps) { Rect().fill(.accent).frame(width: 60, height: 60).id("map" + str(i)) }
            }.frame(width: 60, height: 60).backdrop(material: on ? "displacement" : nil, displacement: amount, blur: 0.5).id("lens")
        }
        """)
        let host = try XCTUnwrap(view.mountedLayer("lens"))
        XCTAssertNil(host.surface?.glass)
        let map = try XCTUnwrap(view.attachmentLayer(id: "map0")?.superlayer)
        let filter = { (host.filters?.first as? NSObject)?.value(forKey: "inputAmount") as? CGFloat }
        let backdrop = { host.sublayers?.first { String(describing: type(of: $0)) == "CABackdropLayer" } }
        XCTAssertEqual(filter(), 40)
        XCTAssertEqual(map.name, LoomBackdropDisplacement.mapName)
        XCTAssertEqual(backdrop()?.bounds.size, CGSize(width: 60, height: 60))
        XCTAssertEqual([try XCTUnwrap(backdrop()).zPosition, map.zPosition], [0, -1])
        view.runtime.handle("lens", [.bool(true), .double(24), .int(2)])
        view.updateNow()
        XCTAssertEqual(filter(), 24)
        XCTAssertEqual(view.attachmentLayer(id: "map1")?.superlayer?.name, LoomBackdropDisplacement.mapName)
        view.runtime.handle("lens", [.bool(false), .double(24), .int(1)])
        view.updateNow()
        XCTAssertNil(host.filters?.first)
        XCTAssertNil(backdrop())
        XCTAssertNil(map.name)
        XCTAssertEqual(map.zPosition, 0)
        withExtendedLifetime(window) {}
    }
}

final class GlassAncestorPressTests: XCTestCase {
    func testFlaggedChildGlassTakesTheHitAreaPress() throws {
        let root = try XCTUnwrap(LoomTestPage(document: document("""
        ZStack {
            ZStack {
                ZStack {}.frame(width: 40, height: 40).glass(radius: 999, interactive: true, ancestorPress: true).id("glass")
            }.frame(width: 64, height: 64).onTap { emit("tap") }.id("hit")
            ZStack {
                ZStack {}.frame(width: 40, height: 40).glass(radius: 999, interactive: true).id("plain")
            }.frame(width: 64, height: 64).onTap { emit("tap") }.id("row")
        }
        """), trust: .app).root)
        let hit = try XCTUnwrap(root.descendant(id: "hit"))
        let glass = try XCTUnwrap(root.descendant(id: "glass"))
        XCTAssertTrue(LoomGlassTouchPlan.target(hit) === glass)
        let row = try XCTUnwrap(root.descendant(id: "row"))
        XCTAssertNil(LoomGlassTouchPlan.target(row))
        XCTAssertTrue(LoomGlassTouchPlan.target(glass) === glass)
    }
}

final class BounceScaleTests: XCTestCase {
    func testBounceStartsAtTheGivenScale() throws {
        let view = try openPage("""
        state on = false
        on show() { on = true }
        ZStack {
            if on {
                Rect().frame(width: 40, height: 40).transition("bounce@0.5").id("pill")
            }
        }
        """, width: 100, height: 100, encoded: true)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        XCTAssertTrue(view.handle("show"))
        view.updateNow()
        var found: Element?
        view.runtime.root.forEachDescendant { if found == nil, $0.style.id == "pill" { found = $0 } }
        let layer = try XCTUnwrap(found?.renderObject as? CALayer)
        let appear = try XCTUnwrap(layer.animation(forKey: "appear") as? CASpringAnimation)
        XCTAssertEqual((appear.fromValue as? NSNumber)?.doubleValue ?? 0, 0.5, accuracy: 0.0001)
        let opacity = try XCTUnwrap(layer.animation(forKey: "appearOpacity") as? CABasicAnimation)
        XCTAssertEqual(opacity.duration, 0.2, accuracy: 0.0001)
        _ = window
    }
}
