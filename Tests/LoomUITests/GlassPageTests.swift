import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

/// The glass a page draws with the system's layers, and glass segments.
final class GlassPageTests: LoomUITestCase {
    func testReduceTransparencySwitchesGlassAndMaterialOnAnOpenPage() throws {
        let saved = LoomAccessibilityDisplay.reduceTransparency
        defer {
            LoomAccessibilityDisplay.reduceTransparency = saved
            LoomAccessibilityDisplay.refresh()
        }
        LoomAccessibilityDisplay.reduceTransparency = { false }
        let view = try hostedPage("""
        VStack {
            Rect().frame(width: 90, height: 40).glass(radius: 18).id("pane")
            Rect().frame(width: 90, height: 40).backdrop(material: "menu").id("menu")
        }
        """)
        let glass = try XCTUnwrap(try layer(view, "pane").surface?.glass)
        let menu = try XCTUnwrap(try layer(view, "menu").surface?.material)
        LoomAccessibilityDisplay.reduceTransparency = { true }
        LoomAccessibilityDisplay.refresh()
        view.updateNow()
        XCTAssertNil(view.mountedLayer("pane")?.surface?.glass)
        XCTAssertNil(view.mountedLayer("menu")?.surface?.material)
        XCTAssertNil(glass.root.superlayer?.superlayer)
        XCTAssertNil(menu.root.superlayer?.superlayer)
        LoomAccessibilityDisplay.reduceTransparency = { false }
        LoomAccessibilityDisplay.refresh()
        view.updateNow()
        XCTAssertNotNil(try layer(view, "pane").surface?.glass)
        XCTAssertNotNil(try layer(view, "menu").surface?.material)
    }

    func testShapedGlassFallbackUsesAnIndependentGaussianBlur() throws {
        let glass = LoomGlass()
        glass.configure(key: LoomGlassKey(dark: false, tint: [0, 0, 0, 1], shaped: true),
                        tint: LoomTheme.rgb(0), border: LoomTheme.rgb(0))
        let filter = try XCTUnwrap(glass.root.backgroundFilters?.first as? CIFilter)
        XCTAssertEqual(filter.name, "CIGaussianBlur")
        XCTAssertEqual(filter.value(forKey: kCIInputRadiusKey) as? CGFloat, 20)
    }

    func testBakedGlassReusesOneImageForEachTint() throws {
        let view = try hostedPage("""
        VStack(spacing: 4) {
            for i in range(6) {
                HStack { Text("\\(i)") }.frame(width: 40, height: 20)
                    .glass(radius: 10, tint: i % 2 == 0 ? "accent" : "red", tintAlpha: 0.96, appearance: "dark", border: true, shadow: false, interactive: false, look: "baked").id("g\\(i)")
            }
        }
        """)
        let baked = try (0..<6).map { try XCTUnwrap(try layer(view, "g\($0)").surface?.baked?.contents) as CFTypeRef }
        XCTAssertTrue(baked[0] === baked[2] && baked[2] === baked[4])
        XCTAssertTrue(baked[1] === baked[3] && baked[3] === baked[5])
        XCTAssertFalse(baked[0] === baked[1])
    }

    func testBakedPartsGoWhenTemplateGlassArrivesAndItGoesWithTheBackdrop() throws {
        let view = try hostedPage("""
        ZStack(alignment: .topLeading) {
            ZStack {}.frame(width: 200, height: 150).glass(radius: 12).offset(x: 100, y: 75).id("glass")
        }.frame(width: 400, height: 300)
        """)
        view.renderer.glassFactory = nil
        let element = try XCTUnwrap(view.element(id: "glass"))
        let layer = LoomLayer()
        layer.frame = CGRect(x: 0, y: 0, width: 200, height: 150)
        let baked = CALayer()
        layer.addSublayer(baked)
        let surface = layer.surfaceIfNeeded()
        surface.baked = baked
        view.renderer.applyGlass(layer, interactive: LoomGlassTouchPlan.isInteractive(element), image: nil, path: "", clipRadius: 0,
                                 layout: (true, 12, 52.5, -60, 20), group: nil, flags: 512, radius: 12, strength: 0.3, tint: LoomTheme.rgb(0xFFFFFF, 0.3))
        XCTAssertNil(surface.baked)
        XCTAssertNil(baked.superlayer)
        let legacy = try XCTUnwrap(surface.glass)
        XCTAssertTrue(legacy.root.superlayer === layer)
        view.renderer.applyGlass(layer, interactive: false, image: nil, path: "", clipRadius: 0,
                                 layout: nil, group: nil, flags: 1 << 14, radius: 0, strength: 0, tint: nil)
        XCTAssertNil(surface.glass)
        XCTAssertNil(legacy.root.superlayer)
    }

    func testThemeSwitchesReachTheGlassAndTheNativeSegments() throws {
        try LoomMacPageView.withSoftwareSnapshot {
            let view = try hostedPage("""
            state tab = 0
            ZStack(alignment: .topLeading) {
                Segments(titles: ["One", "Two"], binding: $tab, glassSize: "xl").offset(x: 100, y: 40).id("seg")
                ZStack {}.frame(width: 200, height: 60).glass(radius: 30).offset(x: 100, y: 120).id("glass")
            }.frame(width: 400, height: 300)
            """)
            func picture() throws -> Data {
                let frame = view.rect(of: try XCTUnwrap(view.element(id: "seg")))
                let image = try XCTUnwrap(view.snapshotImage(scale: 1))
                let cropped = try XCTUnwrap(image.cropping(to: frame.integral))
                return try XCTUnwrap(NSBitmapImageRep(cgImage: cropped).representation(using: .png, properties: [:]))
            }
            func dark() throws -> Bool { try XCTUnwrap(try layer(view, "glass").surface?.glass?.key).dark }
            let light = try picture()
            XCTAssertFalse(try dark())
            view.replaceTheme(.dark)
            view.updateNow()
            let night = try picture()
            XCTAssertTrue(try dark())
            XCTAssertNotEqual(light, night)
            view.replaceTheme(.light)
            view.updateNow()
            XCTAssertFalse(try dark())
            XCTAssertEqual(try picture(), light)
            view.update(context: LoomUIContext(theme: .dark, localize: { $0 }))
            view.updateNow()
            XCTAssertTrue(try dark())
            XCTAssertEqual(try picture(), night)
        }
    }

    func testTheFirstTitleOfGlassSegmentsWithoutASelectionCanBePicked() throws {
        let view = try hostedPage("""
        state tab = -1
        ZStack(alignment: .topLeading) {
            Segments(titles: ["One", "Two", "Three"], binding: $tab, glassSize: "xl").offset(x: 100, y: 40).id("seg")
        }.frame(width: 400, height: 300)
        """)
        var segments = try XCTUnwrap(view.session.handle?.observe([.string("segmentSlots"), .string("seg")]))
        _ = try XCTUnwrap(segments.rect())
        let slot = try XCTUnwrap(segments.items(minimum: 32) { $0.rect() }?.first)
        let p = CGPoint(x: 100 + slot.midX, y: 58)
        view.mouseDown(with: event(view, .leftMouseDown, p, at: CACurrentMediaTime()))
        view.mouseUp(with: event(view, .leftMouseUp, p, pressure: 0, at: CACurrentMediaTime()))
        XCTAssertEqual(view.runtime.value(of: "tab"), .int(0))
    }

    private static let segments = """
    state tab = 0
    state over = false
    ZStack(alignment: .topLeading) {
        Rect().fill("#FFFFFF").frame(width: 420, height: 160)
        Segments(titles: ["One", "Two", "Three"], binding: $tab, glassSize: "xl").offset(x: 100, y: 40).onHover { over = hovering }.id("seg")
    }.frame(width: 420, height: 160)
    """

    func testGlassSegmentsSelectOnRelease() throws {
        let view = try openPage(Self.segments, width: 420, height: 160, encoded: true)
        keepWindow(view)
        view.updateNow()
        let element = try XCTUnwrap(view.element(id: "seg"))
        let frame = view.rect(of: element)
        XCTAssertEqual(frame.size, CGSize(width: 210, height: 40))
        var segments = try XCTUnwrap(view.session.handle?.observe([.string("segmentSlots"), .string("seg")]))
        XCTAssertEqual(segments.rect(), frame)
        let slots = try XCTUnwrap(segments.items(minimum: 32) { $0.rect() })
        XCTAssertEqual(slots, [CGRect(x: 3, y: 3, width: 67, height: 34), CGRect(x: 70, y: 3, width: 66, height: 34), CGRect(x: 136, y: 3, width: 71, height: 34)])
        let centers = slots.map { CGPoint(x: frame.minX + $0.midX, y: frame.minY + $0.midY) }
        guard centers.count == 3 else { return XCTFail("Missing live segment centers") }
        func move(_ point: CGPoint) -> Value? {
            view.mouseMoved(with: event(view, .mouseMoved, point, clicks: 0, pressure: 0, at: CACurrentMediaTime()))
            return view.runtime.value(of: "over")
        }
        XCTAssertEqual(move(centers[0]), .bool(true))
        XCTAssertEqual(move(centers[1]), .bool(true))
        XCTAssertEqual(move(centers[0]), .bool(true))
        XCTAssertEqual(move(CGPoint(x: 20, y: 140)), .bool(false))
        let at = centers[2]
        view.mouseDown(with: event(view, .leftMouseDown, at))
        XCTAssertEqual(view.runtime.value(of: "tab"), .int(0))
        view.mouseUp(with: event(view, .leftMouseUp, at))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "tab"), .int(2))
    }

    func testDisablingPressedNativeSegmentsLeavesTheSelection() throws {
        let view = try hostedPage("""
        state locked = false
        state tab = 0
        ZStack(alignment: .topLeading) {
            Segments(titles: ["One", "Two", "Three"], binding: $tab, glassSize: "xl").disabled(locked).offset(x: 100, y: 40).id("seg")
        }.frame(width: 400, height: 300)
        """)
        var segments = try XCTUnwrap(view.session.handle?.observe([.string("segmentSlots"), .string("seg")]))
        _ = try XCTUnwrap(segments.rect())
        let slot = try XCTUnwrap(segments.items(minimum: 32) { $0.rect() }?.last)
        let p = CGPoint(x: 100 + slot.midX, y: 58)
        view.mouseDown(with: event(view, .leftMouseDown, p, at: CACurrentMediaTime()))
        XCTAssertTrue(try segmentInteraction(view, "seg").tracking)
        set(view, "locked", .bool(true))
        XCTAssertFalse(try segmentInteraction(view, "seg").tracking)
        view.mouseUp(with: event(view, .leftMouseUp, p, pressure: 0, at: CACurrentMediaTime()))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "tab"), .int(0))
        XCTAssertEqual(try segmentSelection(view, "seg").index, 0)
    }
}
