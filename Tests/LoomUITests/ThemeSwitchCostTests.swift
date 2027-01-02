import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ThemeSwitchCostTests: LoomUITestCase {
    private let source = """
    state on = true
    ScrollView {
        VStack(spacing: 8) {
            Text("Title").font(.headline)
            Text("Read the [terms](https://example.com) and **agree**").markdown()
            Text { Span("plain "); Span("red").color(.red); Span(" link").link("u"); Span(" code").code() }
            Text("Tinted").color(.accent).padding(6).background(.surface).border(.separator, 1).cornerRadius(6)
            Divider()
            Rect().frame(width: 40, height: 20).fill(.accent)
            Rect().frame(width: 40, height: 20).background("#ff0000")
            Image("checkmark").color(.accent).frame(width: 16, height: 16)
            Toggle(isOn: $on)
            List {
                for i in range(12) {
                    HStack(spacing: 10) {
                        Circle().frame(width: 30, height: 30).fill(.accent)
                        VStack(spacing: 2, alignment: .leading) { Text("Row \\(i)").font(.headline); Text("[more](u) about \\(i)").markdown().color(.secondary) }
                        Spacer()
                    }.padding(8)
                }
            }.background(.card)
        }.padding(12)
    }.background(.background)
    """

    private func makeView(_ theme: LoomTheme, height: CGFloat = 900, source: String? = nil) throws -> LoomMacPageView {
        let doc = try Document(data: LoomCompiler.compile(source ?? self.source).encoded())
        return shown(openPage(document: doc, context: LoomUIContext(theme: theme, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 360, height: height)))
    }

    private func makeHiddenView() throws -> (LoomMacPageView, NSView) {
        let view = try makeView(.light), host = try XCTUnwrap(view.window), parent = NSView(frame: view.frame)
        host.contentView = parent
        parent.addSubview(view)
        parent.isHidden = true
        return (view, parent)
    }

    private func snapshot(_ view: LoomMacPageView) -> [UInt8] {
        view.updateNow()
        CATransaction.flush()
        return [UInt8](try! picture(of: view.layer!, view.bounds))
    }

    private func pixelsOver(_ tolerance: Int, _ a: [UInt8], _ b: [UInt8]) -> Int {
        XCTAssertEqual(a.count, b.count)
        var count = 0
        var i = 0
        while i + 3 < min(a.count, b.count) {
            if abs(Int(a[i]) - Int(b[i])) > tolerance || abs(Int(a[i + 1]) - Int(b[i + 1])) > tolerance || abs(Int(a[i + 2]) - Int(b[i + 2])) > tolerance || abs(Int(a[i + 3]) - Int(b[i + 3])) > tolerance { count += 1 }
            i += 4
        }
        return count
    }

    func testAColourOnlySwitchDoesNoLayoutShapingDetachOrRender() throws {
        let view = try makeView(.light)
        let shapings = view.text.layouts, renders = view.renderPasses, layers = view.content.sublayers
        view.replaceTheme(.dark)
        XCTAssertEqual(view.text.layouts, shapings, "no text shaping")
        XCTAssertEqual(view.renderPasses, renders, "no render walk")
        XCTAssertEqual(view.content.sublayers, layers)
        XCTAssertTrue(view.theme.isDark)
    }

    func testTheSamePaletteIsANoOp() throws {
        let view = try makeView(.light)
        view.replaceTheme(.dark)
        let renders = view.renderPasses
        var copy = LoomTheme.dark
        copy.images = { _ in nil }
        view.replaceTheme(copy)
        view.replaceTheme(.dark)
        XCTAssertEqual(view.renderPasses, renders)
    }

    func testTheSwitchedScreenLooksLikeAFreshOpenInTheNewTheme() throws {
        let switched = try makeView(.light)
        switched.replaceTheme(.dark)
        let fresh = try makeView(.dark)
        XCTAssertEqual(pixelsOver(2, snapshot(switched), snapshot(fresh)), 0)
        switched.replaceTheme(.light)
        XCTAssertEqual(pixelsOver(2, snapshot(switched), snapshot(try makeView(.light))), 0)
    }

    func testRowsCreatedAfterTheSwitchUseTheNewTheme() throws {
        let switched = try makeView(.light, height: 260)
        switched.replaceTheme(.dark)
        let fresh = try makeView(.dark, height: 260)
        for view in [switched, fresh] {
            guard let scroll = view.firstScroll() else { return XCTFail("no scroll") }
            for _ in 0..<10 { view.scroll(scroll, by: 40) }
            view.updateNow()
        }
        XCTAssertEqual(pixelsOver(2, snapshot(switched), snapshot(fresh)), 0)
    }

    func testAFontChangeTakesTheFullPath() throws {
        let view = try makeView(.light)
        var bigger = LoomTheme.dark
        bigger.fontSizes["body"] = (15, "regular")
        let renders = view.renderPasses
        view.replaceTheme(bigger)
        view.updateNow()
        XCTAssertEqual(view.renderPasses, renders + 1)
        XCTAssertGreaterThan(view.renderPasses, renders)
        XCTAssertEqual(view.text.theme.fontSizes["body"]?.0, 15)
    }

    func testRichTextKeepsItsLinesAndRedrawsInTheNewInks() throws {
        let system = TextSystem(theme: .light)
        let key = TextKey(text: "", font: FontSpec(), lineLimit: 0, align: .start, strike: false, underline: false, spans: .list([.record(["text": "a "]), .record(["text": "red", "color": .string("red")]), .record(["text": " link", "link": .string("u")])]))
        guard let box = system.layout(key, width: 300, generation: nil) else { return XCTFail("no box") }
        XCTAssertFalse(box.inks.isEmpty)
        let lines = box.lines
        let version = box.inkVersion
        box.recolor(.dark)
        XCTAssertTrue(box.lines.elementsEqual(lines, by: ===), "the shaped lines are kept")
        XCTAssertNotEqual(box.inkVersion, version)
        let resolved = box.inks.map { LoomTheme.dark.color($0.ref, default: $0.fallback) }
        let fresh = TextSystem(theme: .dark).layout(key, width: 300, generation: nil)!
        func draw(_ b: TextBox) -> [UInt8] {
            let ctx = CGContext(data: nil, width: 200, height: 40, bitsPerComponent: 8, bytesPerRow: 800, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            b.draw(in: ctx, color: LoomTheme.dark.color(nil, default: "text"), height: 40)
            return Array(UnsafeBufferPointer(start: ctx.data!.assumingMemoryBound(to: UInt8.self), count: 200 * 40 * 4))
        }
        XCTAssertFalse(resolved.isEmpty)
        XCTAssertEqual(draw(box), draw(fresh))
    }

    func testNativeControlsAreUpdatedNotRecreated() throws {
        var made: [ThemeRecordingControl] = []
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.nativeControls = [.toggle]
        context.makeNativeControl = { _, _ in let f = ThemeRecordingControl(); made.append(f); return f }
        let doc = try Document(data: LoomCompiler.compile("state on = true\nVStack { Toggle(isOn: $on) }").encoded())
        let view = openPage(document: doc, context: context, frame: NSRect(x: 0, y: 0, width: 300, height: 100))
        shown(view)
        XCTAssertEqual(made.count, 1)
        let passes = view.renderPasses
        var dark = context
        dark.theme = .dark
        view.update(context: dark)
        XCTAssertEqual(made.count, 1, "the native view is kept")
        XCTAssertEqual(made.first?.themes.last, true)
        XCTAssertEqual(view.renderPasses, passes + 1)
    }

    func testHiddenThemeBurstSettlesBeforeReveal() throws {
        let (view, parent) = try makeHiddenView()
        let passes = view.renderPasses
        view.replaceTheme(.dark)
        view.replaceTheme(.light)
        view.replaceTheme(.dark)
        XCTAssertTrue(view.theme.isDark)
        XCTAssertEqual(view.renderPasses, passes)
        XCTAssertEqual(view.renderer.root.backgroundColor, LoomTheme.light.colors["background"])
        awaitMain()
        XCTAssertEqual(view.renderPasses, passes + 1)
        parent.isHidden = false
        XCTAssertEqual(view.renderPasses, passes + 1)
        let fresh = try makeView(.dark)
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(fresh)), 0)
    }

    func testHiddenPresentationUpdatesDeferOneForcedThemePass() throws {
        let (view, parent) = try makeHiddenView()
        let passes = view.renderPasses
        view.performPresentationUpdate {
            view.replaceTheme(.dark)
            view.updateNow()
        }
        view.replaceTheme(.light)
        view.replaceTheme(.dark)
        XCTAssertTrue(view.theme.isDark)
        XCTAssertEqual(view.renderPasses, passes)
        XCTAssertEqual(view.renderer.root.backgroundColor, LoomTheme.light.colors["background"])
        awaitMain()
        XCTAssertEqual(view.renderPasses, passes + 1)
        parent.isHidden = false
        XCTAssertEqual(view.renderPasses, passes + 1)
        let fresh = try makeView(.dark)
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(fresh)), 0)
    }

    func testUnhidingAppliesAPendingPresentationThemeAsAForcedPass() throws {
        let (view, parent) = try makeHiddenView()
        let full = view.renderPasses
        view.replaceTheme(.dark)
        XCTAssertEqual(view.renderPasses, full)
        parent.isHidden = false
        XCTAssertEqual(view.renderPasses, full + 1)
        XCTAssertEqual(view.renderer.root.backgroundColor, LoomTheme.dark.colors["background"])
    }

    func testVisiblePresentationUpdateAppliesItsForcedThemePassAtOnce() throws {
        let view = try makeView(.light)
        let full = view.renderPasses
        view.replaceTheme(.dark)
        XCTAssertEqual(view.renderPasses, full + 1)
        XCTAssertEqual(view.renderer.root.backgroundColor, LoomTheme.dark.colors["background"])
    }

    func testAForcedColourSwitchKeepsLayersAndShapedText() throws {
        let view = try makeView(.light)
        let shapings = view.text.layouts, layers = view.content.sublayers, full = view.renderPasses
        view.replaceTheme(.dark)
        XCTAssertEqual(view.renderPasses, full + 1)
        XCTAssertEqual(view.text.layouts, shapings)
        XCTAssertEqual(view.content.sublayers, layers)
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(try makeView(.dark))), 0)
        view.replaceTheme(.light)
        XCTAssertEqual(view.text.layouts, shapings)
        XCTAssertEqual(view.content.sublayers, layers)
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(try makeView(.light))), 0)
    }

    func testAForcedSwitchDrawsTheImagesOfTheNewTheme() throws {
        func theme(_ base: LoomTheme, _ color: CGColor) -> LoomTheme {
            var theme = base
            theme.images = { _ in
                let context = CGContext(data: nil, width: 20, height: 20, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
                context.setFillColor(color)
                context.fill(CGRect(x: 0, y: 0, width: 20, height: 20))
                return context.makeImage()
            }
            return theme
        }
        let source = "VStack { Image(\"badge\").frame(width: 40, height: 40); Text(\"Title\") }.background(.background)"
        let first = theme(.light, LoomTheme.rgb(0xff0000)), second = theme(.dark, LoomTheme.rgb(0x00ff00)), third = theme(.dark, LoomTheme.rgb(0x0000ff))
        let view = try makeView(first, source: source)
        view.replaceTheme(second)
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(try makeView(second, source: source))), 0)
        view.replaceTheme(third)
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(try makeView(third, source: source))), 0)
    }

    func testANewContextStillRebuildsItsLayers() throws {
        let view = try makeView(.light)
        let initialPasses = view.renderPasses
        view.update(context: LoomUIContext(theme: .dark, localize: { $0 }))
        XCTAssertGreaterThan(view.renderPasses, initialPasses)
        let refreshed = view.renderPasses
        view.performPresentationUpdate {
            view.update(context: LoomUIContext(theme: .light, localize: { $0 }))
            view.replaceTheme(.light)
        }
        XCTAssertGreaterThan(view.renderPasses, refreshed)
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(try makeView(.light))), 0)
    }

    func testAForcedColourSwitchDoesNotStopAScroll() throws {
        let view = try makeView(.light, height: 200)
        let scroll = try XCTUnwrap(view.firstScroll())
        var clock = Date().timeIntervalSince1970
        for phase in [128, 1] + Array(repeating: 2, count: 9) + [4] as [Int64] {
            view.scrollWheel(with: try event(phase == 1 || phase == 2 ? -10 : 0, phase: phase, at: clock), at: CGPoint(x: 100, y: 100))
            _ = view.display.advance(to: clock)
            clock += 1.0 / 120
        }
        for _ in 0..<3 {
            clock += 1.0 / 120
            _ = view.display.advance(to: clock)
        }
        let offset = scroll.scrollOffset.y
        view.replaceTheme(.dark)
        XCTAssertTrue(view.shownScroll(in: scroll.style.id)?.glides == true)
        for _ in 0..<6 {
            clock += 1.0 / 120
            _ = view.display.advance(to: clock)
        }
        XCTAssertGreaterThan(scroll.scrollOffset.y, offset)
    }

    func testDetachedThemeBurstAppliesOnImmediateReattachment() throws {
        let view = try makeView(.light)
        let host = try XCTUnwrap(view.window)
        let canvas = NSView(frame: view.frame)
        host.contentView = canvas
        canvas.addSubview(view)
        view.removeFromSuperview()
        XCTAssertNil(view.window)
        let passes = view.renderPasses
        view.replaceTheme(.dark)
        view.replaceTheme(.light)
        canvas.addSubview(view)
        XCTAssertEqual(view.renderPasses, passes)

        view.removeFromSuperview()
        var larger = LoomTheme.dark
        larger.fontSizes["body"] = (18, "regular")
        view.replaceTheme(.dark)
        view.replaceTheme(larger)
        XCTAssertEqual(view.renderPasses, passes)
        canvas.addSubview(view)
        XCTAssertEqual(view.renderPasses, passes + 1)
        XCTAssertEqual(view.text.theme.fontSizes["body"]?.0, 18)
        let shown = try makeView(.light)
        shown.replaceTheme(larger)
        XCTAssertEqual(pixelsOver(2, snapshot(view), snapshot(shown)), 0)
    }

    func testUnhidingAnAncestorAppliesOnlyTheLatestTheme() throws {
        let (view, parent) = try makeHiddenView()
        let passes = view.renderPasses
        view.replaceTheme(.dark)
        view.replaceTheme(.light)
        view.replaceTheme(.dark)
        parent.isHidden = false
        XCTAssertEqual(view.renderer.root.backgroundColor, LoomTheme.dark.colors["background"])
        XCTAssertEqual(view.renderPasses, passes + 1)
        awaitMain()
        XCTAssertEqual(view.renderPasses, passes + 1)
    }

    func testRevealUsesLatestThemeForPendingContent() throws {
        let view = try makeView(.light, source: """
        state show = false
        VStack {
            if show {
                Rect().frame(width: 40, height: 40).fill(.accent).id("new")
            }
        }
        """)
        let passes = view.renderPasses
        view.isHidden = true
        view.replaceTheme(.dark)
        view.replaceTheme(.light)
        view.replaceTheme(.dark)
        view.runtime.set("show", .bool(true))
        view.isHidden = false
        let layer = try XCTUnwrap(view.attachmentLayer(id: "new"))
        XCTAssertEqual(layer.backgroundColor, LoomTheme.dark.colors["accent"])
        XCTAssertEqual(view.renderPasses, passes + 1)
    }

    func testHiddenContextRefreshAppliesImmediatelyAndSupersedesPendingTheme() throws {
        let view = try makeView(.light)
        let passes = view.renderPasses
        view.isHidden = true
        view.replaceTheme(.dark)
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }))
        XCTAssertEqual(view.renderPasses, passes + 1)
        XCTAssertFalse(view.theme.isDark)
        view.isHidden = false
        XCTAssertEqual(view.renderPasses, passes + 1)
    }

    func testQueuedThemeDoesNotKeepDetachedViewAlive() throws {
        let doc = try Document(data: LoomCompiler.compile("Text(\"Title\")").encoded())
        weak var weakView: LoomMacPageView?
        autoreleasepool {
            let view = openPage(document: doc)
            weakView = view
            view.isHidden = true
            view.replaceTheme(.dark)
            XCTAssertFalse(view.isCommitted)
        }
        XCTAssertNil(weakView)
    }
}
