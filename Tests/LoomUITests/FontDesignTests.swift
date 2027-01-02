import CLoomMacDisplay
import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI
@testable import LoomTools

final class FontDesignTests: XCTestCase {
    private func texts(_ source: String) throws -> [Element] {
        let view = try openPage(source, width: 300, height: 300, encoded: true)
        var out: [Element] = []
        view.tree.forEachDescendant { if $0.kind == .text { out.append($0) } }
        return out
    }

    private func legacy(_ base: NSFont, _ design: NSFontDescriptor.SystemDesign) -> NSFont {
        NSFont(descriptor: base.fontDescriptor.withDesign(design)!, size: base.pointSize)!
    }

    private func assertSame(_ a: NSFont, _ b: NSFont, _ text: String, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(a.fontName, b.fontName, file: file, line: line)
        XCTAssertEqual(a.pointSize, b.pointSize, file: file, line: line)
        func width(_ f: NSFont) -> Double { CTLineGetTypographicBounds(CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: f])), nil, nil, nil) }
        XCTAssertEqual(width(a), width(b), file: file, line: line)
    }

    func testRoundedFontsMatchTheLegacyFontDesign() throws {
        let t = try texts("""
        VStack {
            Text("500").font(size: 20, weight: .bold, design: .rounded)
            Text("12:59").font(size: 13).fontDesign(.rounded)
            Text("42").font(size: 15, weight: .bold).monospaced().fontDesign(.rounded)
            Text("Serif").font(size: 14).design(.serif)
            Text("plain").font(size: 13)
        }
        """)
        let theme = LoomTheme.light
        assertSame(theme.font(t[0].effectiveFont), legacy(.boldSystemFont(ofSize: 20), .rounded), "500")
        assertSame(theme.font(t[1].effectiveFont), legacy(.systemFont(ofSize: 13), .rounded), "12:59")
        assertSame(theme.font(t[2].effectiveFont), legacy(.monospacedSystemFont(ofSize: 15, weight: .bold), .rounded), "42")
        assertSame(theme.font(t[3].effectiveFont), legacy(.systemFont(ofSize: 14), .serif), "Serif")
        assertSame(theme.font(t[4].effectiveFont), .systemFont(ofSize: 13), "plain")
        XCTAssertNotEqual(theme.font(t[0].effectiveFont).fontName, NSFont.boldSystemFont(ofSize: 20).fontName)
    }

    private func glyphs(_ lines: [CTLine]) -> [CGGlyph] {
        var out: [CGGlyph] = []
        for line in lines {
            for case let run as CTRun in CTLineGetGlyphRuns(line) as NSArray {
                var glyphs = [CGGlyph](repeating: 0, count: CTRunGetGlyphCount(run))
                CTRunGetGlyphs(run, CFRange(location: 0, length: glyphs.count), &glyphs)
                out += glyphs
            }
        }
        return out
    }

    private func glyphs(_ text: String, _ font: NSFont) -> [CGGlyph] {
        glyphs([CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: font]))])
    }

    func testFontFeaturesTurnOnOpenTypeTagsAndInherit() throws {
        let t = try texts("""
        VStack {
            Text("$5").font(size: 24, weight: .bold, design: .rounded, features: ["cv09"])
            Text("$6").font(size: 24, weight: .bold, design: .rounded)
            Text("$7").font(size: 24).fontFeatures(["bad!", "x"])
            Text("$8").font(size: 24).fontFeatures("cv09,ss01,cv09")
        }.fontFeatures(["ss01"])
        """)
        XCTAssertEqual(t[0].effectiveFont.features, "cv09")
        XCTAssertEqual(t[1].effectiveFont.features, "ss01")
        XCTAssertEqual(t[2].effectiveFont.features, "ss01", "a list without a valid tag inherits")
        XCTAssertEqual(t[3].effectiveFont.features, "cv09,ss01")
        XCTAssertNil(FontSpec().features)
        XCTAssertEqual(FontSpec(features: "cv09").featureSet, t[0].effectiveFont.featureSet)
        let font = LoomTheme.light.font(t[0].effectiveFont)
        let settings = (font as NSFont).fontDescriptor.object(forKey: .featureSettings) as? [[NSFontDescriptor.FeatureKey: Any]]
        XCTAssertEqual(settings?.first?[NSFontDescriptor.FeatureKey(rawValue: kCTFontOpenTypeFeatureTag as String)] as? String, "cv09")
        XCTAssertEqual(font.pointSize, 24)
    }

    func testFontFeaturesDrawTheAlternateGlyph() throws {
        let view = try openPage("""
        state alternate = false
        Text("$").font(size: 48, weight: .bold, design: .rounded).fontFeatures(alternate ? ["cv09"] : []).id("t")
        """, width: 80, height: 80)
        let window = makeWindow(view, deferred: true)
        defer { window.contentView = nil }
        view.updateNow()
        let e = try XCTUnwrap(view.element(id: "t"))
        func drawn() throws -> (glyphs: [CGGlyph], pixels: Data) {
            let box = try XCTUnwrap(view.text.box(e, maxWidth: e.frame.width))
            let image = try XCTUnwrap(view.snapshotImage(scale: 2))
            return (glyphs(box.lines), try XCTUnwrap(image.dataProvider?.data) as Data)
        }
        let rounded = legacy(.boldSystemFont(ofSize: 48), .rounded)
        let tag = NSFontDescriptor.FeatureKey(rawValue: kCTFontOpenTypeFeatureTag as String)
        let value = NSFontDescriptor.FeatureKey(rawValue: kCTFontOpenTypeFeatureValue as String)
        let alternateFont = try XCTUnwrap(NSFont(descriptor: rounded.fontDescriptor.addingAttributes([.featureSettings: [[tag: "cv09", value: 1]]]), size: 48))
        XCTAssertNotEqual(glyphs("$", rounded), glyphs("$", alternateFont), "the rounded system font has a cv09 dollar sign")

        let plain = try drawn()
        XCTAssertEqual(plain.glyphs, glyphs("$", rounded))
        view.runtime.set("alternate", .bool(true))
        view.updateNow()
        let alternate = try drawn()
        XCTAssertEqual(alternate.glyphs, glyphs("$", alternateFont))
        XCTAssertNotEqual(alternate.pixels, plain.pixels)
        view.runtime.set("alternate", .bool(false))
        view.updateNow()
        let back = try drawn()
        XCTAssertEqual(back.glyphs, plain.glyphs)
        XCTAssertEqual(back.pixels, plain.pixels)
    }

    func testSpansFromDataTakeAPostScriptFontName() throws {
        let view = try openPage("""
        state spans = [["text": "Typewriter", "name": "AmericanTypewriter"], ["text": " Missing", "name": "NoSuchFace-Bold"], ["text": " plain"]]
        Text(spans: spans).font(size: 15, weight: .semibold).lineLimit(1).id("t")
        """, width: 400, height: 40)
        view.updateNow()
        let box = try XCTUnwrap(view.attachmentLayers(id: "t").lazy.compactMap(LoomMacKeptPaint).compactMap { ($0 as? PaintedText)?.box ?? ($0 as? (LiveTextLayer, TextBox))?.1 }.first)
        var fonts: [String] = []
        for line in box.lines {
            for case let run as CTRun in CTLineGetGlyphRuns(line) as NSArray {
                let attributes = CTRunGetAttributes(run) as NSDictionary
                let font = attributes[kCTFontAttributeName as String] as! CTFont
                XCTAssertEqual(CTFontGetSize(font), 15)
                fonts.append(CTFontCopyPostScriptName(font) as String)
            }
        }
        let named = try XCTUnwrap(NSFont(name: "AmericanTypewriter", size: 15))
        let semibold = NSFont.systemFont(ofSize: 15, weight: .semibold)
        XCTAssertEqual(fonts.first, CTFontCopyPostScriptName(named) as String)
        XCTAssertEqual(fonts.dropFirst().first, CTFontCopyPostScriptName(semibold) as String)
        XCTAssertEqual(Array(glyphs(box.lines).prefix(10)), glyphs("Typewriter", named))
        let source = Value.list([.record(["text": .string("a"), "name": .string("Georgia-Bold")])])
        XCTAssertEqual(LoomParsedSpans(LoomSpans.parse(source)).asValueList(), source)
    }

    func testGlyphAtlasesTakeFontFeatures() throws {
        let plain = try XCTUnwrap(LoomGlyphAtlasSpec(LoomRecord(["glyphs": .string("$1"), "size": .int(24), "design": .string("rounded")])))
        let alternate = try XCTUnwrap(LoomGlyphAtlasSpec(LoomRecord(["glyphs": .string("$1"), "size": .int(24), "design": .string("rounded"), "features": .list([.string("cv09")])])))
        XCTAssertNil(plain.font.features)
        XCTAssertEqual(alternate.font.features, "cv09")
        XCTAssertNotEqual(plain, alternate)
    }

    func testDesignInheritsAndDefaultResets() throws {
        let t = try texts("""
        state round = true
        VStack {
            Text("a").font(size: 13)
            Text("b").font(size: 13).fontDesign(.default)
            Text("c").font(size: 13).monospaced("digits")
        }.fontDesign(round ? "rounded" : "default")
        """)
        let theme = LoomTheme.light
        assertSame(theme.font(t[0].effectiveFont), legacy(.systemFont(ofSize: 13), .rounded), "a")
        assertSame(theme.font(t[1].effectiveFont), .systemFont(ofSize: 13), "b")
        assertSame(theme.font(t[2].effectiveFont), legacy(.monospacedDigitSystemFont(ofSize: 13, weight: .regular), .rounded), "c1")
        XCTAssertEqual(t[0].effectiveFont.designName, "rounded")
        XCTAssertNil(FontSpec().designName)
    }

    func testChangingTheDesignRelaysOutTheText() throws {
        let view = try rendered("""
        state round = false
        Text("1000000").font(size: 20, weight: .bold).fontDesign(round ? "rounded" : "default").id("t")
        """, width: 300, height: 100, encoded: true)
        let e = try XCTUnwrap(view.element(id: "t"))
        let before = try XCTUnwrap(view.text.box(e, maxWidth: e.frame.width)).size.width
        view.runtime.set("round", .bool(true))
        view.updateNow()
        XCTAssertEqual(view.element(id: "t")?.effectiveFont.designName, "rounded")
        let after = try XCTUnwrap(view.text.box(e, maxWidth: e.frame.width)).size.width
        let rounded = CTLineGetTypographicBounds(CTLineCreateWithAttributedString(NSAttributedString(string: "1000000", attributes: [.font: legacy(.boldSystemFont(ofSize: 20), .rounded)])), nil, nil, nil)
        XCTAssertEqual(after, ceil(rounded), accuracy: 1)
        XCTAssertNotEqual(before, after)
    }
}

final class ResizeInkTests: LoomUITestCase {
    private func liveLayer(_ view: LoomMacPageView, _ id: String) throws -> LiveTextLayer {
        try XCTUnwrap(view.attachmentLayers(id: id).compactMap { (LoomMacKeptPaint($0) as? (LiveTextLayer, TextBox))?.0 }.first, id)
    }

    func testLiveResizeKeepsBoxes() throws {
        let source = """
        state count = 200
        ScrollView {
            List(spacing: 0) {
                for i in range(count) {
                    HStack(spacing: 8) {
                        Text("Title \\(i)").font(size: 14, weight: "medium").lineLimit(1)
                        Spacer()
                        Text("12:\\(i % 60)").font(size: 12).color(.secondary).lineLimit(1)
                    }.padding(h: 12, v: 10).frame(height: 44).fillWidth()
                }
            }
        }
        """
        let view = try shown(openPage(source, width: 320, height: 400, encoded: true))
        view.text.sharedBoxes = nil

        let layouts0 = view.text.layouts

        view.viewWillStartLiveResize()
        for width in Array(321...380) + (320...379).reversed() {
            view.setFrameSize(CGSize(width: width, height: 400))
            view.updateNow()
        }
        view.viewDidEndLiveResize()

        XCTAssertEqual(view.text.layouts, layouts0)
    }

    func testLiveTextIsReadyBeforeTheTransactionCommits() throws {
        let source = """
        state caption = "Before"
        Text(caption).id("label").font(size: 14).lineLimit(1).fillWidth()
        """
        let view = openPage(document: try LoomCompiler.compile(source), frame: NSRect(x: 0, y: 0, width: 320, height: 64), rendersInitially: false)
        CATransaction.begin()
        defer { CATransaction.commit() }
        view.updateNow()
        let live = try liveLayer(view, "label")
        XCTAssertFalse(live.needsDisplay())
        XCTAssertNotNil(live.contents)
        let version = live.version
        set(view, "caption", .string("After"))
        XCTAssertEqual(live.version, version + 1)
        XCTAssertEqual(live.box?.key.text, "After")
        XCTAssertFalse(live.needsDisplay())
        XCTAssertNotNil(live.contents)
        view.updateNow()
        XCTAssertEqual(live.version, version + 1)
        XCTAssertFalse(live.needsDisplay())
    }

    func testBatchedLiveTextMatchesTheDirectDrawBeforeTheTransactionCommits() throws {
        let source = """
        state prefix = "Row"
        VStack(spacing: 4) {
            for i in range(12) { Text(prefix + " \\(i) with a longer caption").id("row\\(i)").font(size: 13).lineLimit(1).fillWidth() }
        }.fillWidth()
        """
        let view = openPage(document: try LoomCompiler.compile(source), frame: NSRect(x: 0, y: 0, width: 320, height: 400), rendersInitially: false)
        CATransaction.begin()
        defer { CATransaction.commit() }
        view.updateNow()
        func liveLayers() throws -> [LiveTextLayer] {
            try (0..<12).map { try liveLayer(view, "row\($0)") }
        }
        func assertDrawn(_ layers: [LiveTextLayer], _ expected: String) throws {
            for (i, live) in layers.enumerated() {
                XCTAssertFalse(live.needsDisplay())
                XCTAssertEqual(live.box?.key.text, "\(expected) \(i) with a longer caption")
                let drawn = try XCTUnwrap(live.contents.map { $0 as! CGImage })
                let box = try XCTUnwrap(live.box)
                let direct = try XCTUnwrap(LiveTextLayer.Raster(box: box, color: live.color, offset: live.offset, scale: live.contentsScale, width: drawn.width, height: drawn.height, space: try XCTUnwrap(drawn.colorSpace)).draw())
                XCTAssertEqual(drawn.dataProvider?.data as Data?, direct.dataProvider?.data as Data?)
            }
        }
        let layers = try liveLayers()
        try assertDrawn(layers, "Row")
        let versions = layers.map(\.version)
        set(view, "prefix", .string("Line"))
        XCTAssertEqual(try liveLayers().map(\.version), versions.map { $0 + 1 })
        try assertDrawn(try liveLayers(), "Line")
    }

    func testSmallLabelsShareACanvasAndMatchAFreshOne() throws {
        let view = try hostedPage("""
        VStack(spacing: 4) {
            for word in ["9", "12:41", "gjpqy", "Wide", "сб"] { Text(word).id(word).font(size: 11).lineLimit(1).fillWidth() }
        }.fillWidth()
        """)
        view.setFrameSize(CGSize(width: 320, height: 160))
        view.updateNow()
        let space = try XCTUnwrap(CGColorSpace(name: CGColorSpace.sRGB))
        for word in ["9", "12:41", "gjpqy", "Wide", "сб"] {
            let live = try liveLayer(view, word)
            let box = try XCTUnwrap(live.box)
            for (width, height) in [(41, 28), (64, 32), (47, 30)] {
                XCTAssertLessThan(LoomBitmap.rowBytes(width) * height, 16 << 10)
                let raster = LiveTextLayer.Raster(box: box, color: live.color, offset: CGPoint(x: 1, y: 2), scale: 2, width: width, height: height, space: space)
                let shared = try XCTUnwrap(raster.draw())
                let fresh = try XCTUnwrap(LoomRasterSpace.context(width: width, height: height, space: space))
                fresh.translateBy(x: 0, y: CGFloat(height))
                fresh.scaleBy(x: 2, y: -2)
                fresh.translateBy(x: 1, y: 2)
                box.draw(in: fresh, color: live.color, height: box.size.height, backingScale: 2, isolated: true)
                XCTAssertEqual([shared.width, shared.height], [width, height])
                XCTAssertEqual(pixels(shared), pixels(try XCTUnwrap(fresh.makeImage())), word)
            }
        }
    }

    func testLiveTextLayerDoesNotRedrawWhenOnlyContainerWidthChanges() throws {
        let source = """
        VStack(spacing: 8) {
            Text("Leading label").id("lead").padding(h: 12, v: 4).lineLimit(1).fillWidth()
            Text("Centered label").id("mid").textAlign(.center).padding(h: 12, v: 4).lineLimit(1).fillWidth()
            Text("Trailing label").id("trail").textAlign(.trailing).padding(h: 12, v: 4).lineLimit(1).fillWidth()
        }.padding(12).lineLimit(1).fillWidth()
        """
        let view = try openPage(source, width: 320, height: 200, encoded: true)
        let window = keepWindow(frame: view.frame, style: [.titled, .resizable])
        window.colorSpace = .sRGB
        window.contentView = view
        view.updateNow()

        let labels = try ["lead", "mid", "trail"].map { try liveLayer(view, $0) }
        XCTAssertFalse(labels[0].needsDisplayOnBoundsChange)
        let versions = labels.map(\.version)
        let positions = labels.map { $0.frame.minX }
        view.viewWillStartLiveResize()
        for width in 321...420 {
            view.setFrameSize(CGSize(width: width, height: 200))
            view.updateNow()
        }
        XCTAssertEqual(labels.map(\.version), versions)
        for (i, shift) in [CGFloat(0), 50, 100].enumerated() {
            XCTAssertEqual(labels[i].frame.minX - positions[i], shift, accuracy: i == 1 ? 1 : 0.5)
        }
        for width in (320...419).reversed() {
            view.setFrameSize(CGSize(width: width, height: 200))
            view.updateNow()
        }
        view.viewDidEndLiveResize()
        XCTAssertEqual(labels.map(\.version), versions)
        XCTAssertEqual(labels[2].frame.minX, positions[2], accuracy: 0.5)
    }

    func testQueuedTextCannotRepaintACollapsedLayer() throws {
        let view = try openPage("""
        state width = 172
        ZStack { Text("Queued before collapse").font(size: 14).lineLimit(1).frame(width: width, height: 30).id("label") }
        """, width: 172, height: 30)
        let label = try XCTUnwrap(view.attachmentLayer(id: "label"))
        let box = try XCTUnwrap(LoomMacKeptPaint(label).flatMap { ($0 as? PaintedText)?.box ?? ($0 as? (LiveTextLayer, TextBox))?.1 })
        XCTAssertNotNil(LoomMacKeptPaint(label))
        set(view, "width", .int(0))
        CATransaction.flush()
        XCTAssertNil(label.contents)
        XCTAssertNil(LoomMacKeptPaint(label))
        set(view, "width", .int(172))
        let reopened = try XCTUnwrap(view.attachmentLayer(id: "label"))
        let paint = LoomMacKeptPaint(reopened)
        let live = paint as? (LiveTextLayer, TextBox)
        XCTAssertNotNil(reopened.contents ?? live?.0.contents)
        XCTAssertTrue(((paint as? PaintedText)?.box ?? live?.1) === box)
    }

    func testCompactRasterMatchesFullDrawPixelForPixelAndSkipsResizeReraster() throws {
        let source = """
        VStack(spacing: 6, alignment: .leading) {
            Text("Default label").id("t0").padding(h: 16, v: 4).fillWidth()
            Text("Popcorn jumpy Quiz").id("t1").font(size: 17).fillWidth()
            Text("Ångström Ç ẞ Ệ ỹ ǅ ff").id("t2").font(size: 13, weight: "bold").padding(h: 12, v: 4).fillWidth()
            Text("العربية لغة").id("t3").textAlign(.trailing).padding(h: 12, v: 4).fillWidth()
            Text("Trailing plain").id("t4").textAlign(.trailing).fillWidth()
            Text("Smooth menu title").id("t5").font(size: 13).smoothFonts().padding(h: 8, v: 4).fillWidth()
            Text("Tap **bold** and [link](https://example.com) here").id("t6").markdown().padding(h: 20, v: 6).fillWidth()
            Text("Underlined gy").id("t7").underline().padding(h: 10, v: 4).fillWidth()
            Text("Struck through").id("t8").strikethrough().padding(h: 10, v: 4).fillWidth()
            Text("Italic lean ff fl").id("t9").font(size: 22).markdown().italic().padding(h: 8, v: 4).fillWidth()
        }.padding(10).fillWidth()
        """
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 420, height: 600))
        let window = keepWindow(frame: view.frame, style: [.titled, .resizable])
        window.colorSpace = .sRGB
        window.contentView = view
        view.updateNow()

        let color = CGColor(srgbRed: 0, green: 0, blue: 0, alpha: 1)
        let o = TextLayer.outset
        var compactCount = 0
        for index in 0..<10 {
            let e = try XCTUnwrap(view.element(id: "t\(index)"))
            let box = view.text.box(e, maxWidth: e.frame.width)
            let size = e.frame.size
            for scale in [CGFloat(1), 2] {
                let plan = TextRasterizer.plan(box, color: color, size: size, scale: scale, inset: e.style.padding, align: e.style.textAlign, space: LoomRasterSpace.sRGB)
                guard plan.mode != 0 else { continue }
                compactCount += 1
                guard let fullImg = TextRasterizer.draw(box, color: color, size: size, scale: scale, inset: e.style.padding, align: e.style.textAlign, space: LoomRasterSpace.sRGB),
                      let compImg = TextRasterizer.raster(plan, box: box) else {
                    XCTFail("missing image for \(e.style.id)")
                    continue
                }
                let ox = Int(o.width * scale)
                let x = plan.mode == 1 ? ox : fullImg.width - ox - compImg.width
                let height = fullImg.height - compImg.height
                XCTAssertEqual(height % 2, 0)
                let context = try XCTUnwrap(LoomRasterSpace.context(width: fullImg.width, height: fullImg.height, space: LoomRasterSpace.sRGB))
                context.draw(compImg, in: CGRect(x: x, y: height / 2, width: compImg.width, height: compImg.height))
                XCTAssertEqual(pixels(fullImg), pixels(try XCTUnwrap(context.makeImage())), e.style.id)
            }
        }
        XCTAssertGreaterThanOrEqual(compactCount, 14)

        hold(TextLayer.drawsIntoStores, false) { TextLayer.drawsIntoStores = $0 }
        let view2 = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 420, height: 600))
        let window2 = keepWindow(frame: view2.frame, style: [.titled, .resizable])
        window2.colorSpace = .sRGB
        window2.contentView = view2
        view2.updateNow()

        let rendered0 = TextRasterizer.shared.rendered
        view2.viewWillStartLiveResize()
        for width in Array(421...460) + (420...459).reversed() {
            view2.setFrameSize(CGSize(width: width, height: 600))
            view2.updateNow()
        }
        view2.viewDidEndLiveResize()

        XCTAssertEqual(TextRasterizer.shared.rendered, rendered0)
    }
}
