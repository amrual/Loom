import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class SpoilerTests: XCTestCase {
    func render(_ source: String) throws -> (LoomMacPageView, NSWindow) {
        let view = try openPage(source, width: 400, height: 200, encoded: true)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        return (view, window)
    }

    func click(_ view: LoomMacPageView, _ p: CGPoint) {
        view.mouseDown(with: event(view, .leftMouseDown, p, at: 0))
        view.mouseUp(with: event(view, .leftMouseUp, p, at: 0))
    }

    func testResizeDuringRevealKeepsDustAndFadingGlyphsTogether() throws {
        let view = try rendered("""
        state wide = false
        VStack {
            Text("Code ||1234||").markdown(.rich).textAlign(.center).frame(width: wide ? 260 : 160, height: wide ? 52 : 28).id("line")
        }
        """, width: 300, height: 100)
        let layer = try XCTUnwrap(view.attachmentLayer(id: "line"))
        let dust = try XCTUnwrap(layer.sublayers?.first { $0 is CAEmitterLayer })
        let initial = dust.frame
        click(view, dust.convert(CGPoint(x: dust.bounds.midX, y: dust.bounds.midY), to: view.layer))
        view.updateNow()
        let overlay = try XCTUnwrap(layer.sublayers?.first { $0.contents != nil && $0.animation(forKey: "opacity") != nil })
        let original = overlay.frame
        let animation = try XCTUnwrap(overlay.animation(forKey: "opacity"))
        let fade = try XCTUnwrap(dust.animation(forKey: "opacity"))
        view.runtime.set("wide", .bool(true))
        view.updateNow()
        XCTAssertTrue(!(layer.sublayers?.contains { $0 is CAEmitterLayer && $0.opacity > 0 } ?? false))
        XCTAssertEqual(layer.bounds.size, CGSize(width: 260, height: 52))
        XCTAssertEqual(dust.frame, initial.offsetBy(dx: 50, dy: 12))
        XCTAssertEqual(overlay.frame.midX, original.midX + 50)
        XCTAssertEqual(overlay.frame.midY, original.midY + 12)
        XCTAssertTrue(overlay.superlayer === layer)
        XCTAssertTrue(dust.superlayer === layer)
        XCTAssertEqual(dust.opacity, 0)
        XCTAssertTrue(overlay.animation(forKey: "opacity") === animation)
        XCTAssertTrue(dust.animation(forKey: "opacity") === fade)
        let resized = try XCTUnwrap(overlay.contents as AnyObject?)
        view.updateNow()
        XCTAssertTrue(overlay.contents as AnyObject? === resized)
        view.runtime.set("wide", .bool(false))
        view.updateNow()
        XCTAssertEqual(dust.frame, initial)
        XCTAssertEqual(overlay.frame, original)
        XCTAssertTrue(overlay.animation(forKey: "opacity") === animation)
        let raster = try XCTUnwrap(overlay.contents as AnyObject?)
        layer.bounds.size.width += 20
        view.updateNow()
        XCTAssertTrue(overlay.contents as AnyObject? === raster)
        XCTAssertEqual(overlay.frame.midX, original.midX + 10)
        XCTAssertEqual(dust.frame, initial.offsetBy(dx: 10, dy: 0))
        layer.contentsScale *= 2
        view.updateNow()
        XCTAssertEqual(overlay.contentsScale, layer.contentsScale)
        XCTAssertFalse(overlay.contents as AnyObject? === raster)
        XCTAssertTrue(overlay.animation(forKey: "opacity") === animation)
    }

    func testImageSpansDrawOnlyInTheirOwnSpoilerPass() throws {
        let context = try XCTUnwrap(CGContext(data: nil, width: 24, height: 24, bitsPerComponent: 8, bytesPerRow: 128, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue))
        context.setFillColor(CGColor(gray: 1, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: 24, height: 24))
        let icon = try XCTUnwrap(context.makeImage())
        var theme = LoomTheme.light
        theme.imageScale = 2
        theme.images = { _ in icon }
        let doc = try LoomCompiler.compile("""
        state label = []
        VStack { Text(spans: label).frame(width: 240, height: 32).id("label") }
        """)
        func spans(_ secret: String, _ visible: String) -> Value {
            .list([
                .record(["text": .string("#"), "image": .string(secret), "spoiler": .bool(true)]),
                .record(["text": .string("    ")]),
                .record(["text": .string("#"), "image": .string(visible)])
            ])
        }
        let view = openPage(document: doc, theme: theme, initialState: ["label": spans("a", "b")], frame: NSRect(x: 0, y: 0, width: 260, height: 44))
        view.updateNow()
        let layer = try XCTUnwrap(view.attachmentLayer(id: "label"))
        let label = try XCTUnwrap(view.element(id: "label"))
        let box = view.text.box(label, maxWidth: label.frame.width)
        let rects = try box.embeddedRects(box.images.map { $0.range }).map { try XCTUnwrap($0) }
        XCTAssertEqual(rects.count, 2)
        func alphas(_ mode: TextBox.SpoilerMode) throws -> [UInt8] {
            let raster = try XCTUnwrap(TextRasterizer.draw(box, color: CGColor(gray: 0, alpha: 1), size: box.size, scale: 2, inset: Insets(), align: .start, space: LoomRasterSpace.sRGB, spoiler: mode))
            let data = try XCTUnwrap(raster.dataProvider?.data as Data?)
            return rects.map { rect in
                let x = Int((rect.midX + TextLayer.outset.width) * 2)
                let y = Int((rect.midY + TextLayer.outset.height) * 2)
                return data[y * raster.bytesPerRow + x * 4 + 3]
            }
        }
        XCTAssertEqual(try alphas(.hidden), [0, 255])
        XCTAssertEqual(try alphas(.only), [255, 0])
        XCTAssertEqual(try alphas(.shown), [255, 255])
        let dust = try XCTUnwrap(layer.sublayers?.first { $0 is CAEmitterLayer })
        click(view, dust.convert(CGPoint(x: dust.bounds.midX, y: dust.bounds.midY), to: view.layer))
        view.updateNow()
        let overlay = try XCTUnwrap(layer.sublayers?.first { $0.contents != nil && $0.animation(forKey: "opacity") != nil })
        view.runtime.set("label", spans("a", "c"))
        view.updateNow()
        XCTAssertTrue(!(layer.sublayers?.contains { $0 is CAEmitterLayer && $0.opacity > 0 } ?? false))
        XCTAssertTrue(overlay.superlayer === layer)
        view.runtime.set("label", spans("d", "c"))
        view.updateNow()
        XCTAssertFalse(!(layer.sublayers?.contains { $0 is CAEmitterLayer && $0.opacity > 0 } ?? false))
        XCTAssertNil(overlay.superlayer)
        XCTAssertEqual(layer.sublayers?.first { $0 is CAEmitterLayer }?.opacity, 1)
    }

    func testRichMarkdownAndSpansMarkSpoilers() {
        let r = LoomRichMarkdown.parse("code ||1234|| and \\|| a || lone")
        XCTAssertEqual(r.string, "code 1234 and || a || lone")
        XCTAssertEqual(r.spoilers, [NSRange(location: 5, length: 4)])
        let list: Value = [["text": "a "], ["text": "b", "spoiler": true], ["text": "c", "spoiler": true, "weight": "bold"]]
        XCTAssertEqual(LoomSpans.parse(list).spoilers, [NSRange(location: 2, length: 2)], "adjacent spoiler runs merge")
    }

    func testHiddenSpoilerHasDustAndClickRevealsIt() throws {
        let (view, window) = try render("VStack { Text(\"Your code is ||123456||, keep it\").id(\"label\").markdown(.rich).padding(leading: 10, top: 10) }")
        let e = try XCTUnwrap(text(view))
        let box = try XCTUnwrap(view.text.box(e, maxWidth: e.frame.width))
        XCTAssertEqual(box.spoilers, [NSRange(location: 13, length: 6)])
        let layer = try XCTUnwrap(view.attachmentLayer(id: "label"))
        let dust = layer.sublayers?.compactMap { $0 as? CAEmitterLayer } ?? []
        XCTAssertEqual(dust.count, 1)
        let rect = box.spoilerRects()[0]
        XCTAssertEqual(rect.minY, box.origins[0].y - box.lineHeight + 2)
        XCTAssertEqual(dust[0].frame.minX, rect.minX + 10, accuracy: 0.01)
        XCTAssertEqual(dust[0].emitterCells?.first?.birthRate ?? 0, Float((rect.width - 4) * (rect.height - 4)) * 0.35, accuracy: 0.5)
        XCTAssertEqual(dust[0].speed, 0, "dust is frozen while the window is not key")
        let frame = view.rect(of: e)
        let inside = CGPoint(x: frame.minX + 10 + rect.midX, y: frame.minY + 10 + rect.midY)
        var pointer = try XCTUnwrap(view.session.handle?.observe([.string("pointer"), .double(inside.x), .double(inside.y), .bool(false)]))
        _ = try XCTUnwrap(pointer.byte())
        XCTAssertEqual(try XCTUnwrap(pointer.integer(4)), 1)
        click(view, CGPoint(x: frame.minX + 12, y: inside.y))
        XCTAssertFalse(!(layer.sublayers?.contains { $0 is CAEmitterLayer && $0.opacity > 0 } ?? false), "a click outside the spoiler keeps it hidden")
        click(view, inside)
        XCTAssertTrue(!(layer.sublayers?.contains { $0 is CAEmitterLayer && $0.opacity > 0 } ?? false))
        XCTAssertNil(view.session.handle?.observe([.string("concealed"), .double(inside.x), .double(inside.y)]))
        XCTAssertEqual(layer.sublayers?.compactMap { $0 as? CAEmitterLayer }.first?.animation(forKey: "opacity")?.duration, 0.2)
        view.runtime.set("unused", .int(1))
        view.updateNow()
        XCTAssertTrue(!(layer.sublayers?.contains { $0 is CAEmitterLayer && $0.opacity > 0 } ?? false), "an update with the same text keeps it revealed")
        _ = window
    }

    func testAClickRevealRunsTheTextActionOnceSoTheDocumentKeepsIt() throws {
        let (view, window) = try render("""
        state shown = false
        state reveals = 0
        state phases = ""
        VStack {
            Text(spans: [["text": "Code "], ["text": "123456", "spoiler": !shown]]).id("code")
        }.padding(leading: 10, top: 10).onTextAction {
            phases = phases + phase + ":" + id + ";"
            if phase == "reveal" { shown = true reveals += 1 }
        }
        """)
        let e = try XCTUnwrap(view.element(id: "code"))
        let box = try XCTUnwrap(view.text.box(e, maxWidth: e.frame.width))
        let rect = try XCTUnwrap(box.spoilerRects().first)
        let frame = view.rect(of: e)
        let inside = CGPoint(x: frame.minX + rect.midX, y: frame.minY + rect.midY)
        click(view, CGPoint(x: frame.minX + 2, y: inside.y))
        XCTAssertEqual(view.runtime.value(of: "reveals"), .int(0), "a click beside the spoiler reveals nothing")
        click(view, inside)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "reveals"), .int(1))
        XCTAssertEqual(view.runtime.value(of: "phases"), .string("reveal:spoiler;"))
        let updated = try XCTUnwrap(view.element(id: "code"))
        XCTAssertEqual(view.text.box(updated, maxWidth: updated.frame.width).spoilers, [], "the document drops the spoiler once it is shown")
        click(view, inside)
        XCTAssertEqual(view.runtime.value(of: "reveals"), .int(1), "a revealed text reports nothing again")
        _ = window
    }

    func testReplacingTextDuringRevealRetiresOnlyTheOldSpoiler() throws {
        let doc = try LoomCompiler.compile("""
        state message = "Code ||123456||"
        VStack { Text(message).markdown(.rich).id("message") }
        """)
        let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 80))
        view.updateNow()
        let layer = try XCTUnwrap(view.attachmentLayer(id: "message"))
        let dust = try XCTUnwrap(layer.sublayers?.first { $0 is CAEmitterLayer })
        click(view, dust.convert(CGPoint(x: dust.bounds.midX, y: dust.bounds.midY), to: view.layer))
        view.updateNow()
        let overlay = try XCTUnwrap(layer.sublayers?.first { $0.contents != nil && $0.animation(forKey: "opacity") != nil })
        view.updateNow()
        XCTAssertTrue(overlay.superlayer === layer)
        XCTAssertTrue(dust.superlayer === layer)
        view.runtime.set("message", .string("Code ||654321||"))
        view.updateNow()
        XCTAssertTrue(view.attachmentLayer(id: "message") === layer)
        XCTAssertFalse(!(layer.sublayers?.contains { $0 is CAEmitterLayer && $0.opacity > 0 } ?? false))
        XCTAssertNil(overlay.superlayer)
        XCTAssertNil(dust.superlayer)
        XCTAssertEqual(layer.sublayers?.filter { $0 is CAEmitterLayer }.count, 1)
        let fresh = try XCTUnwrap(layer.sublayers?.first { $0 is CAEmitterLayer })
        click(view, fresh.convert(CGPoint(x: fresh.bounds.midX, y: fresh.bounds.midY), to: view.layer))
        view.updateNow()
        XCTAssertTrue(!(layer.sublayers?.contains { $0 is CAEmitterLayer && $0.opacity > 0 } ?? false))
        XCTAssertEqual(layer.sublayers?.filter { $0.contents != nil && $0.animation(forKey: "opacity") != nil }.count, 1)
    }

    func testRecyclingDuringRevealDetachesTheFadingDustImmediately() throws {
        let view = try rendered("""
        state show = true
        VStack { if show { Text("Code ||123456||").markdown(.rich).id("message") } }
        """, width: 300, height: 80)
        let layer = try XCTUnwrap(view.attachmentLayer(id: "message"))
        let dust = try XCTUnwrap(layer.sublayers?.first { $0 is CAEmitterLayer })
        click(view, dust.convert(CGPoint(x: dust.bounds.midX, y: dust.bounds.midY), to: view.layer))
        view.updateNow()
        XCTAssertNotNil(dust.animation(forKey: "opacity"))
        view.runtime.set("show", .bool(false))
        view.updateNow()
        XCTAssertNil(layer.superlayer)
        XCTAssertNil(dust.superlayer)
        XCTAssertTrue(layer.sublayers?.isEmpty ?? true)
    }

    func testDisabledSpoilerTextPassesClicksToItsRow() throws {
        let (view, window) = try render("state taps = 0\nVStack { HStack { Text(\"Your code is ||123456||, keep it\").id(\"label\").markdown(.rich).disabled(true) }.padding(10).onTap { taps = taps + 1 } }")
        let e = try XCTUnwrap(text(view))
        let box = try XCTUnwrap(view.text.box(e, maxWidth: e.frame.width))
        let layer = try XCTUnwrap(view.attachmentLayer(id: "label"))
        let rect = box.spoilerRects()[0]
        let frame = view.rect(of: e)
        let inside = CGPoint(x: frame.minX + rect.midX, y: frame.minY + rect.midY)
        XCTAssertNil(view.session.handle?.observe([.string("concealed"), .double(inside.x), .double(inside.y)]))
        var pointer = try XCTUnwrap(view.session.handle?.observe([.string("pointer"), .double(inside.x), .double(inside.y), .bool(false)]))
        _ = try XCTUnwrap(pointer.byte())
        XCTAssertNotEqual(try XCTUnwrap(pointer.integer(4)), 1)
        click(view, inside)
        XCTAssertFalse(!(layer.sublayers?.contains { $0 is CAEmitterLayer && $0.opacity > 0 } ?? false), "a disabled text keeps its spoilers hidden")
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1), "the click reaches the row")
        _ = window
    }

    func testRendererFreezesAndThawsDustWithKeyState() throws {
        let (view, window) = try render("VStack { Text(\"a ||b c d e|| f\").id(\"label\").markdown(.rich) }")
        let layer = try XCTUnwrap(view.attachmentLayer(id: "label"))
        let dust = try XCTUnwrap(layer.sublayers?.compactMap { $0 as? CAEmitterLayer }.first)
        view.renderer.dustFrozen = false
        XCTAssertEqual(dust.speed, 1)
        view.renderer.dustFrozen = true
        XCTAssertEqual(dust.speed, 0)
        _ = window
    }

    func testFreezeAndUnfreezeResumesLayerLocalTimeWithoutJumping() {
        let layer = CALayer()
        SpoilerDust.freeze(layer, true)
        let pausedAt = layer.convertTime(CACurrentMediaTime(), from: nil)
        XCTAssertEqual(layer.speed, 0)
        Thread.sleep(forTimeInterval: 0.15)
        XCTAssertEqual(layer.convertTime(CACurrentMediaTime(), from: nil), pausedAt, accuracy: 0.001)
        let resumedWall = CACurrentMediaTime()
        SpoilerDust.freeze(layer, false)
        let resumedLocal = layer.convertTime(resumedWall, from: nil)
        XCTAssertEqual(layer.speed, 1)
        XCTAssertEqual(resumedLocal, pausedAt, accuracy: 0.03)
        Thread.sleep(forTimeInterval: 0.08)
        let advanced = layer.convertTime(CACurrentMediaTime(), from: nil) - resumedLocal
        XCTAssertGreaterThan(advanced, 0.04)
        XCTAssertLessThan(advanced, 0.2)
    }

    func testShimmerMaskMatchesTextViewShimmer() throws {
        let (view, window) = try render("state on = true\nVStack { Text(\"Thinking\").id(\"label\").mask(on ? \"shimmer\" : \"\") }")
        let e = try XCTUnwrap(text(view))
        let layer = try XCTUnwrap(view.attachmentLayer(id: e.style.id))
        let mask = try XCTUnwrap(layer.mask as? CAGradientLayer)
        XCTAssertEqual(mask.frame, layer.bounds.insetBy(dx: -2, dy: -3))
        XCTAssertEqual(mask.locations, [0, 0.15, 0.3])
        let a = try XCTUnwrap(mask.animation(forKey: "textShimmer") as? CABasicAnimation)
        XCTAssertEqual(a.keyPath, "locations")
        XCTAssertEqual(a.duration, 1.6)
        XCTAssertEqual(a.repeatCount, .infinity)
        view.runtime.set("on", .bool(false))
        view.updateNow()
        XCTAssertNil(layer.mask)
        _ = window
    }

    func testShimmersStayOnTheirLayersOutOfAWindow() throws {
        let (view, window) = try render("""
        VStack {
            Text("Thinking").mask("shimmer").id("shimmer")
            Text("Sending").mask("pending").id("pending")
            Rect().frame(width: 80, height: 12).gradient(type: "shimmer", colors: ["#00000020", "#FFFFFF80"], band: 40, duration: 1.2).id("skeleton")
        }
        """)
        func layer(_ id: String) throws -> CALayer { try XCTUnwrap(view.attachmentLayer(id: id)) }
        func band(in layer: CALayer) -> CALayer? {
            layer.animation(forKey: "shimmer") != nil ? layer : layer.sublayers?.lazy.compactMap { band(in: $0) }.first
        }
        let animations = [
            try layer("shimmer").mask?.animation(forKey: "textShimmer"),
            try layer("pending").mask?.animation(forKey: "pendingShimmer"),
            try band(in: layer("skeleton"))?.animation(forKey: "shimmer"),
        ]
        for animation in animations {
            XCTAssertFalse(try XCTUnwrap(animation).isRemovedOnCompletion)
        }
        _ = window
    }

    func testSpoilerViewIsFreed() throws {
        weak var weakView: LoomMacPageView?
        weak var weakLayer: CALayer?
        try autoreleasepool {
            let (view, window) = try render("VStack { Text(\"a ||b|| c\").markdown(.rich).id(\"line\") }")
            weakView = view
            weakLayer = try XCTUnwrap(view.attachmentLayers(id: "line").first)
            let e = try XCTUnwrap(view.element(id: "line"))
            let rect = try XCTUnwrap(view.text.box(e, maxWidth: e.frame.width).spoilerRects().first)
            let frame = view.rect(of: e)
            click(view, CGPoint(x: frame.minX + rect.midX, y: frame.minY + rect.midY))
            window.contentView = nil
            window.close()
        }
        let end = Date().addingTimeInterval(0.5)
        while Date() < end, weakView != nil || weakLayer != nil { RunLoop.current.run(until: Date().addingTimeInterval(0.05)) }
        XCTAssertNil(weakView)
        XCTAssertNil(weakLayer)
    }

    func testTextDustReactsToThePointerAndTwinklesOnceInItsLife() throws {
        let dust = SpoilerDust.make()
        let cell = try XCTUnwrap(dust.emitterCells?.first)
        XCTAssertEqual(cell.lifetime, 1)
        XCTAssertEqual(cell.velocityRange, 20)
        XCTAssertEqual(cell.value(forKey: "mass") as? Double, 3)
        XCTAssertEqual(cell.value(forKey: "massRange") as? Double, 2)
        let behaviors = try XCTUnwrap(dust.value(forKey: "emitterBehaviors") as? [NSObject])
        XCTAssertEqual(behaviors.count, 2)
        XCTAssertEqual(behaviors.first?.value(forKey: "name") as? String, "fingerAttractor")
        XCTAssertEqual(dust.value(forKeyPath: "emitterBehaviors.fingerAttractor.stiffness") as? Double, 4)
        XCTAssertEqual(dust.value(forKeyPath: "emitterBehaviors.fingerAttractor.enabled") as? Bool, false)
        let twinkle = try XCTUnwrap(behaviors.last)
        XCTAssertEqual(twinkle.value(forKey: "keyPath") as? String, "color.alpha")
        XCTAssertEqual(twinkle.value(forKey: "values") as? [Double], [0, 0, 1, 0, -1])
        XCTAssertEqual(twinkle.value(forKey: "additive") as? Bool, true)
    }

    func testSpeckleMatchesTheLegacyTextSpeckleAsset() throws {
        let speckle = try XCTUnwrap(SpoilerDust.speckle)
        var pixels = [UInt8](repeating: 0, count: 64)
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
        let context = try XCTUnwrap(CGContext(data: &pixels, width: 4, height: 4, bitsPerComponent: 8, bytesPerRow: 16, space: space, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        context.draw(speckle, in: CGRect(x: 0, y: 0, width: 4, height: 4))
        let asset: [UInt8] = [
            73, 73, 73, 73, 229, 229, 229, 230, 229, 229, 229, 230, 73, 73, 73, 73,
            229, 229, 229, 230, 255, 255, 255, 255, 255, 255, 255, 255, 229, 229, 229, 230,
            229, 229, 229, 230, 255, 255, 255, 255, 255, 255, 255, 255, 230, 230, 230, 231,
            74, 74, 74, 74, 230, 230, 230, 231, 228, 228, 228, 228, 74, 74, 74, 74,
        ]
        XCTAssertEqual(pixels, asset)
    }
}
