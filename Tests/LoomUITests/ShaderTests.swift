import AppKit
import Metal
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class ShaderTests: XCTestCase {
    override func setUpWithError() throws {
        try XCTSkipUnless(LoomShaders.isAvailable, "no Metal device")
        LoomShaderState.keepsCaptures = true
    }

    override func tearDown() {
        LoomShaderState.keepsCaptures = false
    }

    func render(_ source: String, size: CGSize = CGSize(width: 200, height: 120)) throws -> (LoomView, NSWindow) {
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        let view = LoomView(document: doc, theme: .light, frame: NSRect(origin: .zero, size: size))
        let window = makeWindow(view)
        view.updateNow()
        settle()
        return (view, window)
    }

    private func shaded(_ view: LoomView) throws -> [LoomLayer] {
        func all(_ layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(all) }
        return all(try XCTUnwrap(view.layer)).compactMap { $0 as? LoomLayer }.filter { $0.shader != nil }
    }

    func pixels(_ image: CGImage) -> [UInt8] {
        let w = image.width, h = image.height
        var out = [UInt8](repeating: 0, count: w * h * 4)
        let ctx = CGContext(data: &out, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        return out
    }

    func testModifiersCompileToOneLayoutFreeProp() throws {
        let doc = try LoomCompiler.compile("""
        state amp = 4
        VStack {
            Text("a").shader("wave", amp, 40, [1, 2], .accent, animated: true)
            Text("b").colorEffect("grayscale", 1)
            MetalView("aurora", animated: true).frame(width: 40, height: 40)
        }
        """)
        let runtime = LoomTestPage(document: doc)
        var styles: [Style] = []
        runtime.root.forEachDescendant { if $0.style.shader != .null { styles.append($0.style.snapshot) } }
        XCTAssertEqual(styles.count, 3)
        guard case let .record(wave) = styles[0].shader else { return XCTFail() }
        XCTAssertEqual(wave["value"], .string("wave"))
        XCTAssertEqual(wave["animated"], .bool(true))
        XCTAssertEqual(wave["args"]?.asList?.count, 4)
        guard case let .record(fill) = styles[2].shader else { return XCTFail() }
        XCTAssertEqual(fill["fill"], .bool(true))
        XCTAssertTrue(styles[0].paintsEffects)
        XCTAssertThrowsError(try LoomCompiler.compile("Text(\"a\").shader()"))
        XCTAssertThrowsError(try LoomCompiler.compile("Text(\"a\").shader(\"x\", speed: 2)"))
    }

    func testIdentityShaderReproducesContentExactly() throws {
        let w = 64, h = 32
        let ctx = CGContext(data: nil, width: w, height: h, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
        for y in 0..<h {
            for x in 0..<w {
                ctx.setFillColor(CGColor(srgbRed: CGFloat(x) / 63, green: CGFloat(y) / 31, blue: 0.5, alpha: x % 3 == 0 ? 0.5 : 1))
                ctx.fill(CGRect(x: x, y: y, width: 1, height: 1))
            }
        }
        let image = ctx.makeImage()!
        let page = try ShadedPage(##"Rect().fill("#fff").layerEffect("identity", passes: [["blur": 0]])"##, width: 32, height: 16, scale: 2)
        let out = try page.state.picture(over: shaderTexture(image))
        let a = pixels(image), b = pixels(out)
        XCTAssertEqual(a.count, b.count)
        XCTAssertEqual(zip(a, b).map { abs(Int($0) - Int($1)) }.max(), 0)
    }

    func testGrayscaleAndFillRun() throws {
        let ctx = CGContext(data: nil, width: 8, height: 8, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedFirst.rawValue | CGBitmapInfo.byteOrder32Little.rawValue)!
        ctx.setFillColor(CGColor(srgbRed: 1, green: 0, blue: 0, alpha: 1))
        ctx.fill(CGRect(x: 0, y: 0, width: 8, height: 8))
        let effect = try ShadedPage(##"Rect().fill("#fff").colorEffect("grayscale", 1)"##, width: 8, height: 8)
        let gray = pixels(try effect.state.picture(over: shaderTexture(XCTUnwrap(ctx.makeImage()))))
        XCTAssertEqual(gray[0], gray[1])
        XCTAssertEqual(gray[1], gray[2])
        let fill = pixels(try ShadedPage(#"MetalView("aurora")"#, width: 8, height: 8).state.picture())
        XCTAssertEqual(fill[3], 255)
        XCTAssertNil(LoomShaders.shared.pipeline("no_such_shader"))
    }

    func testTweenedArgumentsDrawThroughTheMetalLayerUntilTheyLand() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let (view, window) = try render("""
        state k = 0
        MetalView("aurora", k, animatesArgs: true).frame(width: 40, height: 30).animation(duration: 0.5, curve: "linear").id("tweened")
        """)
        let state = try XCTUnwrap(try layer(view, id: "tweened").shader)
        XCTAssertNil(state.metalLayer, "a settled view shows one surface frame")
        view.runtime.set("k", .double(1))
        view.updateNow()
        settle()
        let early = state.list
        let metal = try XCTUnwrap(state.metalLayer, "moving arguments present drawables instead of a new surface on every commit")
        XCTAssertFalse(metal.isHidden)
        XCTAssertTrue(state.frameLayer.isHidden)
        RunLoop.main.run(until: Date().addingTimeInterval(0.6))
        view.updateNow()
        XCTAssertNotEqual(state.list, early, "the arguments were still on their way")
        _ = window
    }

    @MainActor func testALiveShaderChangesItsSizeBetweenFrames() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let document = try LoomCompiler.compile("state wide = 8\nHStack(spacing: 0) { MetalView(\"aurora\", animated: true).frame(width: wide, height: 8).id(\"target\"); Spacer() }", trust: .app)
        LoomShaderState.renderQueue.suspend()
        var isSuspended = true
        defer { if isSuspended { LoomShaderState.renderQueue.resume() } }
        let page = try ShadedPage(document, width: 32, height: 8), metal = try XCTUnwrap(page.state.metalLayer)
        XCTAssertEqual(metal.drawableSize, CGSize(width: 8, height: 8))
        page.host.runtime.set("wide", .int(16))
        page.host.updateNow()
        XCTAssertEqual(page.state.list?.width, 16)
        XCTAssertEqual(metal.drawableSize, CGSize(width: 8, height: 8), "a frame is still on its way to the old size")
        LoomShaderState.renderQueue.resume()
        isSuspended = false
        LoomShaderState.renderQueue.sync {}
        settle()
        page.state.tick()
        XCTAssertEqual(metal.drawableSize, CGSize(width: 16, height: 8))
    }

    @MainActor func testAShaderTooWideForAPictureDrawsOnceItFits() throws {
        guard LoomShaders.isAvailable else { throw XCTSkip("Metal device and LoomUI shader library required") }
        let page = try ShadedPage(LoomCompiler.compile("state wide = 20000\nHStack(spacing: 0) { MetalView(\"aurora\").frame(width: wide, height: 8).id(\"target\"); Spacer() }", trust: .app), width: 32, height: 8)
        XCTAssertNil(page.state.list)
        XCTAssertEqual(page.state.draws, 0)
        page.host.runtime.set("wide", .int(16))
        page.host.updateNow()
        XCTAssertEqual(page.state.list?.width, 16)
        XCTAssertEqual(page.state.draws, 1)
    }

    func testShadedViewCapturesItsOwnPaintAndChildrenUpright() throws {
        let (view, window) = try render("""
        ZStack(alignment: .top) {
            Rect().fill("red").frame(width: 100, height: 10)
        }.frame(width: 100, height: 40).background("blue").colorEffect("grayscale", 1)
        """)
        let layers = try shaded(view)
        XCTAssertEqual(layers.count, 1)
        let l = try XCTUnwrap(layers.first), state = try XCTUnwrap(l.shader)
        XCTAssertNil(state.metalLayer, "a view that redraws on demand never makes a CAMetalLayer")
        XCTAssertTrue(l.sublayers?.contains { $0 === state.frameLayer } ?? false)
        XCTAssertEqual(l.sublayers?.count, 1)
        XCTAssertNil(l.backgroundColor)
        XCTAssertNil(l.contents)
        XCTAssertFalse(state.frameLayer.isHidden)
        XCTAssertTrue(state.frameLayer.contents.map { $0 as AnyObject } === state.frameSurfaces.first)
        XCTAssertEqual(state.draws, 1)
        XCTAssertFalse(state.holdsTexture)
        let image = try XCTUnwrap(state.lastCapture)
        let p = pixels(image)
        let top = (2 * image.width + image.width / 2) * 4
        let bottom = ((image.height - 2) * image.width + image.width / 2) * 4
        XCTAssertGreaterThan(Int(p[top]) - Int(p[top + 2]), 120)
        XCTAssertGreaterThan(Int(p[bottom + 2]) - Int(p[bottom]), 120)
        _ = window
    }

    func testArgumentChangesRedrawWithoutLayoutOrCapture() throws {
        let (view, window) = try render("""
        state amount = 0.2
        Text("Hello").padding(8).background("card").colorEffect("grayscale", amount).id("t")
        """)
        let state = try XCTUnwrap(try layer(view, id: "t").shader)
        let captures = state.captures, draws = state.draws, measures = view.layoutEngine.measureCount
        XCTAssertEqual(captures, 1)
        view.runtime.set("amount", .double(0.8))
        view.updateNow()
        settle()
        XCTAssertEqual(state.captures, captures + 1)
        XCTAssertEqual(state.draws, draws + 1)
        XCTAssertTrue(state.holdsTexture)
        let list = state.list
        view.runtime.set("amount", .double(0.5))
        view.updateNow()
        settle()
        XCTAssertEqual(state.captures, captures + 1)
        XCTAssertEqual(state.draws, draws + 2)
        XCTAssertEqual(view.layoutEngine.measureCount, measures)
        XCTAssertNotEqual(state.list, list)
        view.updateNow()
        settle()
        XCTAssertEqual(state.draws, draws + 2)
        _ = window
    }

    func testContentChangesRecapture() throws {
        let (view, window) = try render("""
        state label = "One"
        VStack { Text(label) }.padding(8).shader("identity").id("v")
        """)
        let state = try XCTUnwrap(try layer(view, id: "v").shader)
        XCTAssertEqual(state.captures, 1)
        view.runtime.set("label", .string("Two"))
        view.updateNow()
        settle()
        XCTAssertEqual(state.captures, 2)
        _ = window
    }

    private final class LayoutProbe: CALayer {
        var onLayout: (() -> Void)?

        override func layoutSublayers() {
            super.layoutSublayers()
            let action = onLayout
            onLayout = nil
            action?()
        }
    }

    func testAViewThatChangesWhileAnotherIsCapturedIsCapturedToo() throws {
        let (view, window) = try render("""
        state label = "One"
        state wide = false
        state amount = 0.2
        VStack {
            VStack { Text(label) }.shader("identity").id("first")
            VStack { Rect().fill("red").frame(width: wide ? 60 : 30, height: 10) }.colorEffect("grayscale", amount).id("second")
        }
        """)
        let first = try XCTUnwrap(try layer(view, id: "first").shader), second = try XCTUnwrap(try layer(view, id: "second").shader)
        view.runtime.set("amount", .double(0.8))
        view.updateNow()
        settle()
        XCTAssertTrue(second.holdsTexture, "a view that redraws keeps its picture")
        let captures = [first.captures, second.captures], width = try XCTUnwrap(second.lastCapture).width
        let root = try XCTUnwrap(view.layer), probe = LayoutProbe()
        root.addSublayer(probe)
        settle()
        view.runtime.set("label", .string("Two"))
        view.updateNow()
        XCTAssertTrue(first.waitsForCapture)
        probe.onLayout = {
            view.runtime.set("wide", .bool(true))
            view.updateNow()
        }
        probe.setNeedsLayout()
        LoomShaders.snapshotFrames(under: [root]).forEach { $0.removeFromSuperlayer() }
        XCTAssertNil(probe.onLayout, "the flush of the capture laid the probe out")
        settle()
        XCTAssertEqual([first.captures, second.captures], captures.map { $0 + 1 })
        XCTAssertEqual(try XCTUnwrap(second.lastCapture).width, width * 2)
        _ = window
    }

    func testRemovingTheShaderRestoresThePlainLayer() throws {
        let (view, window) = try render("""
        state amount = 1
        state on = true
        Rect().fill("blue").frame(width: 200, height: 120).colorEffect(on ? "grayscale" : "none", amount)
        """)
        func blue() throws -> Int {
            let picture = try XCTUnwrap(view.snapshotImage(scale: 1)), p = pixels(picture), middle = (picture.height / 2 * picture.width + picture.width / 2) * 4
            return Int(p[middle + 2]) - Int(p[middle])
        }
        let layers = try shaded(view)
        XCTAssertEqual(layers.count, 1)
        XCTAssertLessThan(abs(try blue()), 3)
        view.runtime.set("amount", .double(0.9))
        view.updateNow()
        XCTAssertTrue(try shaded(view).first === layers.first, "an update keeps the shaded layer instead of rebuilding it")
        view.runtime.set("on", .bool(false))
        view.updateNow()
        settle()
        XCTAssertTrue(try shaded(view).isEmpty)
        XCTAssertNil(layers.first?.shader)
        XCTAssertGreaterThan(try blue(), 120)
        _ = window
    }

    func testUnknownShaderKeepsThePlainLayer() throws {
        let (view, window) = try render("VStack { Text(\"x\") }.background(\"blue\").shader(\"no_such_shader\").id(\"v\")")
        let l = try layer(view, id: "v")
        XCTAssertNil(l.shader)
        XCTAssertNotNil(l.backgroundColor)
        _ = window
    }

    func testAnimatedShadersDrawAtMostTheirFrameRate() throws {
        XCTAssertThrowsError(try LoomCompiler.compile(#"Text("x").shader("shimmer", animated: true, fps: 0)"#))
        XCTAssertThrowsError(try LoomCompiler.compile(#"Text("x").shader("shimmer", animated: true, fps: 500)"#))
        let (view, window) = try render("Text(\"x\").shader(\"shimmer\", animated: true, fps: 60).id(\"v\")")
        let state = try XCTUnwrap(try layer(view, id: "v").shader)
        XCTAssertEqual(state.maxFps, 60)
        LoomShaders.ignoresVisibility = true
        defer { LoomShaders.ignoresVisibility = false }
        let ticker = LoomShaderTicker.shared
        ticker.add(state)
        defer { ticker.remove(state) }
        let base = CACurrentMediaTime() + 1000
        var drawn: [Int] = []
        for frame in 0 ..< 12 {
            let due = state.nextTick
            ticker.step(base + Double(frame) / 120)
            if state.nextTick != due { drawn.append(frame) }
        }
        XCTAssertEqual(drawn, [0, 2, 4, 6, 8, 10], "a 60 fps shader draws every other frame of a 120 Hz display")
        _ = window
    }

    func testAnimatedShadersOnlyTickWhileVisible() throws {
        let (view, window) = try render("Text(\"x\").shader(\"shimmer\", animated: true).id(\"v\")")
        XCTAssertNotNil(try layer(view, id: "v").shader)
        XCTAssertFalse(LoomShaderTicker.shared.isRunning)
        let (still, window2) = try render("Text(\"x\").shader(\"grayscale\", 1).id(\"v\")")
        XCTAssertNotNil(try layer(still, id: "v").shader)
        XCTAssertFalse(LoomShaderTicker.shared.isRunning)
        _ = (window, window2)
    }

    func testAShaderInAFadedOutViewWaitsAndComesBackWithItsView() throws {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 40, height: 40), styleMask: [.borderless], backing: .buffered, defer: false)
        window.isReleasedWhenClosed = false
        defer { window.close() }
        let root = CALayer(), group = CALayer(), shader = CALayer()
        root.addSublayer(group)
        group.addSublayer(shader)
        window.contentView?.wantsLayer = true
        window.contentView?.layer?.addSublayer(root)
        XCTAssertFalse(LoomShaderTicker.isFadedOut(shader))
        group.opacity = 0
        XCTAssertTrue(LoomShaderTicker.isFadedOut(shader))
        group.opacity = 1
        let fade = CAKeyframeAnimation(keyPath: "opacity")
        (fade.values, fade.duration, fade.repeatCount) = ([0, 0], 10, .infinity)
        group.add(fade, forKey: "fade")
        CATransaction.flush()
        XCTAssertTrue(LoomShaderTicker.isFadedOut(shader))
        group.removeAnimation(forKey: "fade")
        XCTAssertFalse(LoomShaderTicker.isFadedOut(shader))
    }
}
