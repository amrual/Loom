import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

/// The glass a page draws with the system's layers, and glass segments.
final class GlassPageTests: XCTestCase {
    private func mount(_ source: String) throws -> (LoomMacPageView, NSWindow) {
        let view = try openPage(source, width: 400, height: 300, encoded: true)
        let window = makeWindow(view)
        view.updateNow()
        return (view, window)
    }

    func testShapedGlassFallbackUsesAnIndependentGaussianBlur() throws {
        let glass = LoomGlass()
        glass.configure(key: LoomGlassKey(dark: false, tint: [0, 0, 0, 1], shaped: true),
                        tint: LoomTheme.rgb(0), border: LoomTheme.rgb(0))
        let filter = try XCTUnwrap(glass.root.backgroundFilters?.first as? CIFilter)
        XCTAssertEqual(filter.name, "CIGaussianBlur")
        XCTAssertEqual(filter.value(forKey: kCIInputRadiusKey) as? CGFloat, 20)
    }

    func testBakedPartsGoWhenTemplateGlassArrivesAndItGoesWithTheBackdrop() throws {
        let (view, window) = try mount("""
        ZStack(alignment: .topLeading) {
            ZStack {}.frame(width: 200, height: 150).glass(radius: 12).offset(x: 100, y: 75).id("glass")
        }.frame(width: 400, height: 300)
        """)
        defer { window.close() }
        view.renderer.glassFactory = nil
        let element = try XCTUnwrap(view.element(id: "glass"))
        let layer = LoomLayer()
        layer.frame = CGRect(x: 0, y: 0, width: 200, height: 150)
        let baked = CALayer()
        layer.addSublayer(baked)
        let surface = layer.surfaceIfNeeded()
        surface.baked = baked
        element.withStyle { view.renderer.applyGlass(layer, LoomBackdropStyle($0)) }
        XCTAssertNil(surface.baked)
        XCTAssertNil(baked.superlayer)
        let legacy = try XCTUnwrap(surface.glass)
        XCTAssertTrue(legacy.root.superlayer === layer)
        view.tree.withStyle { view.renderer.applyGlass(layer, LoomBackdropStyle($0)) }
        XCTAssertNil(surface.glass)
        XCTAssertNil(legacy.root.superlayer)
    }

    func testThemeSwitchesReachTheGlassAndTheNativeSegments() throws {
        try LoomMacPageView.withSoftwareSnapshot {
            let (view, window) = try mount("""
            state tab = 0
            ZStack(alignment: .topLeading) {
                Segments(titles: ["One", "Two"], binding: $tab, glassSize: "xl").offset(x: 100, y: 40).id("seg")
                ZStack {}.frame(width: 200, height: 60).glass(radius: 30).offset(x: 100, y: 120).id("glass")
            }.frame(width: 400, height: 300)
            """)
            defer { window.close() }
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

    func testSegmentsThatLoseTheirGlassShowThePillOfTheirValue() throws {
        let (view, window) = try mount("""
        state size = "xl"
        state tab = 1
        ZStack { Segments(titles: ["One", "Two", "Three"], selected: tab, glassSize: size).id("tabs") }.frame(width: 400, height: 300)
        """)
        defer { window.close() }
        let page = try XCTUnwrap(view.session.handle)
        func hasSizedLens() throws -> Bool {
            view.updateNow()
            var state = try XCTUnwrap(page.observe([.string("glassSegments"), .string("tabs")]))
            _ = try XCTUnwrap(state.count())
            return try XCTUnwrap(state.byte()) != 0
        }
        for tab in [1, 2] {
            view.runtime.set("size", .string("xl"))
            set(view, "tab", .int(tab))
            var before = try XCTUnwrap(page.observe([.string("segmentSlots"), .string("tabs")]))
            _ = try XCTUnwrap(before.rect())
            XCTAssertEqual(before.items(minimum: 32) { $0.rect() }?.count, 3)
            XCTAssertTrue(try hasSizedLens())
            set(view, "size", .string(""))
            XCTAssertFalse(try hasSizedLens())
            var surface = view.surface
            surface[2] = .double(Date().timeIntervalSince1970 + 1)
            XCTAssertTrue(view.session.render(surface, []))
            let state = try segmentSelection(view)
            XCTAssertFalse(state.moving)
            XCTAssertEqual(state.index, tab)
            var after = try XCTUnwrap(page.observe([.string("segmentSlots"), .string("tabs")]))
            _ = try XCTUnwrap(after.rect())
            let slots = try XCTUnwrap(after.items(minimum: 32) { $0.rect() })
            XCTAssertEqual(slots.count, 3)
            XCTAssertEqual(try XCTUnwrap(state.frame), slots[tab], "\(tab)")
        }
    }

    func testTheFirstTitleOfGlassSegmentsWithoutASelectionCanBePicked() throws {
        let (view, window) = try mount("""
        state tab = -1
        ZStack(alignment: .topLeading) {
            Segments(titles: ["One", "Two", "Three"], binding: $tab, glassSize: "xl").offset(x: 100, y: 40).id("seg")
        }.frame(width: 400, height: 300)
        """)
        defer { window.close() }
        var segments = try XCTUnwrap(view.session.handle?.observe([.string("segmentSlots"), .string("seg")]))
        _ = try XCTUnwrap(segments.rect())
        let slot = try XCTUnwrap(segments.items(minimum: 32) { $0.rect() }?.first)
        let p = CGPoint(x: 100 + slot.midX, y: 58)
        view.mouseDown(with: try mouse(.leftMouseDown, view, window, p))
        view.mouseUp(with: try mouse(.leftMouseUp, view, window, p))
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
        let window = makeWindow(view)
        view.updateNow()
        defer { window.close() }
        let element = try XCTUnwrap(view.element(id: "seg"))
        let frame = view.rect(of: element)
        XCTAssertEqual(frame.size, CGSize(width: 210, height: 40))
        var segments = try XCTUnwrap(view.session.handle?.observe([.string("segmentSlots"), .string("seg")]))
        XCTAssertEqual(segments.rect(), frame)
        let slots = try XCTUnwrap(segments.items(minimum: 32) { $0.rect() })
        XCTAssertEqual(slots, [CGRect(x: 3, y: 3, width: 67, height: 34), CGRect(x: 70, y: 3, width: 66, height: 34), CGRect(x: 136, y: 3, width: 71, height: 34)])
        let centers = slots.map { CGPoint(x: frame.minX + $0.midX, y: frame.minY + $0.midY) }
        guard centers.count == 3 else { return XCTFail("Missing live segment centers") }
        func move(_ point: CGPoint) throws -> Value? {
            let event = try XCTUnwrap(NSEvent.mouseEvent(with: .mouseMoved, location: view.convert(point, to: nil), modifierFlags: [], timestamp: CACurrentMediaTime(),
                                                         windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 0, pressure: 0))
            view.mouseMoved(with: event)
            return view.runtime.value(of: "over")
        }
        XCTAssertEqual(try move(centers[0]), .bool(true))
        XCTAssertEqual(try move(centers[1]), .bool(true))
        XCTAssertEqual(try move(centers[0]), .bool(true))
        XCTAssertEqual(try move(CGPoint(x: 20, y: 140)), .bool(false))
        let at = centers[2]
        view.mouseDown(with: event(view, .leftMouseDown, at))
        XCTAssertEqual(view.runtime.value(of: "tab"), .int(0))
        view.mouseUp(with: event(view, .leftMouseUp, at))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "tab"), .int(2))
    }

    func testDisablingPressedNativeSegmentsLeavesTheSelection() throws {
        let (view, window) = try mount("""
        state locked = false
        state tab = 0
        ZStack(alignment: .topLeading) {
            Segments(titles: ["One", "Two", "Three"], binding: $tab, glassSize: "xl").disabled(locked).offset(x: 100, y: 40).id("seg")
        }.frame(width: 400, height: 300)
        """)
        defer { window.close() }
        var segments = try XCTUnwrap(view.session.handle?.observe([.string("segmentSlots"), .string("seg")]))
        _ = try XCTUnwrap(segments.rect())
        let slot = try XCTUnwrap(segments.items(minimum: 32) { $0.rect() }?.last)
        let p = CGPoint(x: 100 + slot.midX, y: 58)
        view.mouseDown(with: try mouse(.leftMouseDown, view, window, p))
        XCTAssertTrue(try segmentInteraction(view, "seg").tracking)
        set(view, "locked", .bool(true))
        XCTAssertFalse(try segmentInteraction(view, "seg").tracking)
        view.mouseUp(with: try mouse(.leftMouseUp, view, window, p))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "tab"), .int(0))
        XCTAssertEqual(try segmentSelection(view, "seg").index, 0)
    }

    private func mouse(_ type: NSEvent.EventType, _ view: LoomMacPageView, _ window: NSWindow, _ p: CGPoint) throws -> NSEvent {
        try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(p, to: nil), modifierFlags: [], timestamp: CACurrentMediaTime(),
                                         windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1))
    }
}
