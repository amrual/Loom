import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class DirectSpoilerTests: LoomUITestCase {
    private func page(_ source: String) throws -> LoomMacPageView {
        let view = try hostedPage(source)
        view.setFrameSize(CGSize(width: 400, height: 200))
        view.updateNow()
        return view
    }

    private func concealed(_ layer: CALayer) -> Bool {
        layer.sublayers?.contains { $0 is CAEmitterLayer && $0.opacity > 0 } == true
    }

    private func reveal(_ view: LoomMacPageView, _ dust: CALayer) {
        click(view, dust.convert(CGPoint(x: dust.bounds.midX, y: dust.bounds.midY), to: view.layer))
        view.updateNow()
    }

    func testResizeKeepsTheTextRevealed() throws {
        let view = try shown(openPage("""
        state wide = false
        VStack {
            Text("Code ||1234||").markdown(.rich).textAlign(.center).frame(width: wide ? 260 : 160, height: wide ? 52 : 28).id("line")
        }
        """, width: 300, height: 100))
        let layer = try XCTUnwrap(view.namedLayers(target: .string("line"))?.first)
        let dust = try XCTUnwrap(layer.sublayers?.first { $0 is CAEmitterLayer })
        reveal(view, dust)
        for wide in [true, false] {
            set(view, "wide", .bool(wide))
            XCTAssertEqual(layer.bounds.size, wide ? CGSize(width: 260, height: 52) : CGSize(width: 160, height: 28))
            XCTAssertFalse(concealed(layer))
            XCTAssertNotNil(layer.contents)
        }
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
        let view = shown(openPage(document: doc, theme: theme, initialState: ["label": spans("a", "b")], frame: NSRect(x: 0, y: 0, width: 260, height: 44)))
        let layer = try XCTUnwrap(view.namedLayers(target: .string("label"))?.first)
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
        reveal(view, dust)
        set(view, "label", spans("a", "c"))
        XCTAssertFalse(concealed(layer))
        set(view, "label", spans("d", "c"))
        XCTAssertTrue(concealed(layer))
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
        let view = try page("VStack { Text(\"Your code is ||123456||, keep it\").id(\"label\").markdown(.rich).padding(leading: 10, top: 10) }")
        let e = try XCTUnwrap(text(view))
        let box = try XCTUnwrap(view.text.box(e, maxWidth: e.frame.width))
        XCTAssertEqual(box.spoilers, [NSRange(location: 13, length: 6)])
        XCTAssertNil(view.attachmentLayer(id: "label"))
        let layer = try XCTUnwrap(view.namedLayers(target: .string("label"))?.first)
        let dust = layer.sublayers?.compactMap { $0 as? CAEmitterLayer } ?? []
        XCTAssertEqual(dust.count, 1)
        let cover = try XCTUnwrap(dust.first)
        let rect = try XCTUnwrap(box.spoilerRects().first)
        XCTAssertEqual(rect.minY, box.origins[0].y - box.lineHeight + 2)
        XCTAssertEqual(cover.convert(cover.bounds, to: view.layer).minX, e.frame.minX + rect.minX + 10, accuracy: 0.01)
        XCTAssertEqual(cover.emitterCells?.first?.birthRate ?? 0, Float((rect.width - 4) * (rect.height - 4)) * 0.35, accuracy: 0.5)
        XCTAssertFalse(try XCTUnwrap(view.window).isKeyWindow)
        XCTAssertTrue(view.renderer.dustFrozen)
        let frame = view.rect(of: e)
        let inside = CGPoint(x: frame.minX + 10 + rect.midX, y: frame.minY + 10 + rect.midY)
        var pointer = try XCTUnwrap(view.session.handle?.observe([.string("pointer"), .double(inside.x), .double(inside.y), .bool(false)]))
        _ = try XCTUnwrap(pointer.byte())
        XCTAssertEqual(try XCTUnwrap(pointer.integer(4)), 1)
        click(view, CGPoint(x: frame.minX + 12, y: inside.y))
        XCTAssertTrue(concealed(layer), "a click outside the spoiler keeps it hidden")
        click(view, inside)
        view.updateNow()
        XCTAssertFalse(concealed(layer))
        XCTAssertNil(view.session.handle?.observe([.string("concealed"), .double(inside.x), .double(inside.y)]))
        set(view, "unused", .int(1))
        XCTAssertFalse(concealed(layer), "an update with the same text keeps it revealed")
    }

    func testAClickRevealRunsTheTextActionOnceSoTheDocumentKeepsIt() throws {
        let view = try page("""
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
    }

    func testReplacingRevealedTextRetiresOnlyTheOldSpoiler() throws {
        let doc = try LoomCompiler.compile("""
        state message = "Code ||123456||"
        VStack { Text(message).markdown(.rich).id("message") }
        """)
        let view = shown(openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 80)))
        let layer = try XCTUnwrap(view.namedLayers(target: .string("message"))?.first)
        let dust = try XCTUnwrap(layer.sublayers?.first { $0 is CAEmitterLayer })
        reveal(view, dust)
        view.updateNow()
        set(view, "message", .string("Code ||654321||"))
        XCTAssertTrue(view.namedLayers(target: .string("message"))?.first === layer)
        XCTAssertTrue(concealed(layer))
        XCTAssertNil(dust.superlayer)
        XCTAssertEqual(layer.sublayers?.filter { $0 is CAEmitterLayer }.count, 1)
        let fresh = try XCTUnwrap(layer.sublayers?.first { $0 is CAEmitterLayer })
        reveal(view, fresh)
        XCTAssertFalse(concealed(layer))
    }

    func testRecyclingAfterRevealDetachesDust() throws {
        let view = try shown(openPage("""
        state show = true
        VStack { if show { Text("Code ||123456||").markdown(.rich).id("message") } }
        """, width: 300, height: 80))
        let layer = try XCTUnwrap(view.namedLayers(target: .string("message"))?.first)
        let dust = try XCTUnwrap(layer.sublayers?.first { $0 is CAEmitterLayer })
        reveal(view, dust)
        set(view, "show", .bool(false))
        XCTAssertNil(layer.superlayer)
        XCTAssertNil(dust.superlayer)
        XCTAssertTrue(layer.sublayers?.isEmpty ?? true)
    }

    func testDisabledSpoilerTextPassesClicksToItsRow() throws {
        let view = try page("state taps = 0\nVStack { HStack { Text(\"Your code is ||123456||, keep it\").id(\"label\").markdown(.rich).disabled(true) }.padding(10).onTap { taps = taps + 1 } }")
        let e = try XCTUnwrap(text(view))
        let box = try XCTUnwrap(view.text.box(e, maxWidth: e.frame.width))
        let layer = try XCTUnwrap(view.namedLayers(target: .string("label"))?.first)
        let rect = try XCTUnwrap(box.spoilerRects().first)
        let frame = view.rect(of: e)
        let inside = CGPoint(x: frame.minX + rect.midX, y: frame.minY + rect.midY)
        XCTAssertNil(view.session.handle?.observe([.string("concealed"), .double(inside.x), .double(inside.y)]))
        var pointer = try XCTUnwrap(view.session.handle?.observe([.string("pointer"), .double(inside.x), .double(inside.y), .bool(false)]))
        _ = try XCTUnwrap(pointer.byte())
        XCTAssertNotEqual(try XCTUnwrap(pointer.integer(4)), 1)
        click(view, inside)
        XCTAssertTrue(concealed(layer), "a disabled text keeps its spoilers hidden")
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1), "the click reaches the row")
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
        let view = try page("state on = true\nVStack { Text(\"Thinking\").id(\"label\").mask(on ? \"shimmer\" : \"\") }")
        let e = try XCTUnwrap(text(view))
        let layer = try XCTUnwrap(view.attachmentLayer(id: e.style.id))
        let mask = try XCTUnwrap(layer.mask as? CAGradientLayer)
        XCTAssertEqual(mask.frame, layer.bounds)
        XCTAssertEqual(mask.locations, [0, 0.15, 0.3])
        let a = try XCTUnwrap(mask.animation(forKey: "sweep") as? CABasicAnimation)
        XCTAssertEqual(a.keyPath, "locations")
        XCTAssertEqual(a.duration, 1.6)
        XCTAssertEqual(a.repeatCount, .infinity)
        set(view, "on", .bool(false))
        XCTAssertNil(try XCTUnwrap(view.attachmentLayer(id: "label")).mask)
    }

    func testShimmersStayOnTheirLayersOutOfAWindow() throws {
        let view = try page("""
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
            try layer("shimmer").mask?.animation(forKey: "sweep"),
            try layer("pending").mask?.animation(forKey: "sweep"),
            try band(in: layer("skeleton"))?.animation(forKey: "shimmer"),
        ]
        for animation in animations {
            XCTAssertFalse(try XCTUnwrap(animation).isRemovedOnCompletion)
        }
    }

    func testSpoilerViewIsFreed() throws {
        weak var weakView: LoomMacPageView?
        weak var weakLayer: CALayer?
        try autoreleasepool {
            let view = try openPage("VStack { Text(\"a ||b|| c\").markdown(.rich).id(\"line\") }", height: 200, encoded: true)
            let window = makeWindow(view, style: [.titled])
            view.updateNow()
            weakView = view
            weakLayer = try XCTUnwrap(view.namedLayers(target: .string("line"))?.first)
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
        XCTAssertEqual(speckle.width, 4)
        XCTAssertEqual(speckle.height, 4)
        let asset: [UInt8] = [
            73, 73, 73, 73, 229, 229, 229, 230, 229, 229, 229, 230, 73, 73, 73, 73,
            229, 229, 229, 230, 255, 255, 255, 255, 255, 255, 255, 255, 229, 229, 229, 230,
            229, 229, 229, 230, 255, 255, 255, 255, 255, 255, 255, 255, 230, 230, 230, 231,
            74, 74, 74, 74, 230, 230, 230, 231, 228, 228, 228, 228, 74, 74, 74, 74,
        ]
        XCTAssertEqual(pixels(speckle), asset)
    }
}
