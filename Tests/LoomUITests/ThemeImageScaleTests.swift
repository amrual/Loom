import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class ThemeImageScaleTests: XCTestCase {
    private func icon(pixels: Int) -> CGImage {
        let context = CGContext(data: nil, width: pixels, height: pixels, bitsPerComponent: 8, bytesPerRow: 0,
                                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        context.setFillColor(CGColor(red: 0, green: 0, blue: 1, alpha: 1))
        context.fill(CGRect(x: 0, y: 0, width: pixels, height: pixels))
        return context.makeImage()!
    }

    private func theme(scale: CGFloat, image: CGImage) -> LoomTheme {
        var theme = LoomTheme.light
        theme.images = { $0 == "icon.archiveScaleProbe" ? image : nil }
        theme.imageScale = scale
        return theme
    }
    func testThemeRebuiltForANewScreenScaleReplacesTheCachedIcon() throws {
        let source = """
        VStack(spacing: 0) {
            Image("icon.archiveScaleProbe").contentMode("center").id("icon")
        }
        """
        let doc = try Document(data: LoomCompiler.compile(source, trust: .app).encoded())
        let retina = icon(pixels: 48)
        let view = openPage(document: doc, context: LoomUIContext(theme: theme(scale: 2, image: retina), localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 200, height: 100))
        view.wantsLayer = true
        _ = view.prepareScale(.init(percent: 100, backing: 2))
        view.updateNow()
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "icon"))).size, CGSize(width: 24, height: 24))

        _ = view.prepareScale(.init(percent: 100, backing: 1))
        view.updateNow()
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "icon"))).size, CGSize(width: 24, height: 24))

        let plain = icon(pixels: 24)
        view.replaceTheme(theme(scale: 1, image: plain))
        view.updateNow()
        let shown = try XCTUnwrap(view.attachmentLayers(id: "icon").compactMap { $0.contents }.first)
        XCTAssertEqual((shown as! CGImage).width, 24)
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "icon"))).size, CGSize(width: 24, height: 24))
    }

    private func probeView(_ theme: LoomTheme) throws -> LoomMacPageView {
        let source = """
        VStack(spacing: 0) {
            HStack(spacing: 4) {
                Text("Pinned chat")
                Image("icon.archiveScaleProbe").id("icon")
            }
        }
        """
        let doc = try Document(data: LoomCompiler.compile(source, trust: .app).encoded())
        let view = openPage(document: doc, context: LoomUIContext(theme: theme, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 200, height: 100))
        view.wantsLayer = true
        _ = view.prepareScale(.init(percent: 100, backing: 2))
        view.updateNow()
        return view
    }

    func testIconMeasuredWithAStaleScaleShrinksBackWhenTheScreenThemeArrives() throws {
        let retina = icon(pixels: 48)
        let view = try probeView(theme(scale: 1, image: retina))
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "icon"))).size, CGSize(width: 48, height: 48))

        view.replaceTheme(theme(scale: 2, image: retina))
        view.updateNow()
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "icon"))).size, CGSize(width: 24, height: 24))
    }

    func testIconMeasuredFromAStaleBitmapGrowsBackWhenAThemeWithTheSamePaletteArrives() throws {
        let view = try probeView(theme(scale: 2, image: icon(pixels: 24)))
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "icon"))).size, CGSize(width: 12, height: 12))

        view.replaceTheme(theme(scale: 2, image: icon(pixels: 48)))
        view.updateNow()
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "icon"))).size, CGSize(width: 24, height: 24))
    }

    func testReappliedThemeWhoseProviderNowBakesAtTheRightScaleRemeasuresTheIcon() throws {
        var baked = icon(pixels: 24)
        var drifting = LoomTheme.light
        drifting.images = { $0 == "icon.archiveScaleProbe" ? baked : nil }
        drifting.imageScale = 2
        let view = try probeView(drifting)
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "icon"))).size, CGSize(width: 12, height: 12))

        baked = icon(pixels: 48)
        view.replaceTheme(drifting)
        view.updateNow()
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "icon"))).size, CGSize(width: 24, height: 24))
    }

    func testGlassButtonKeepsItsLabelWidthWhenNewDensityIconsArrive() throws {
        let doc = try LoomCompiler.compile("""
        HStack(spacing: 0) {
            Spacer()
            Button {
                Text("Next Tip").font(size: 13, weight: "medium").lineLimit(1).id("label")
                Image("icon.archiveScaleProbe").id("icon")
            }.spacing(4).justify(.center).pixelCenter("round").padding(leading: 14, trailing: 14)
             .frame(height: 32).clip().glass(radius: 20, interactive: true).id("next")
        }.frame(width: 320)
        """)
        let context = LoomUIContext(theme: theme(scale: 1, image: icon(pixels: 12)), localize: { $0 })
        let view = openPage(document: doc, context: context, frame: CGRect(x: 0, y: 0, width: 320, height: 50))
        _ = view.prepareScale(.init(percent: 100, backing: 1))
        view.updateNow()
        func width(_ id: String) throws -> CGFloat {
            view.rect(of: try XCTUnwrap(view.element(id: id))).width
        }
        let label = try width("label")
        let button = try width("next")
        for density: CGFloat in [1.1, 1.25, 1.5, 1.75, 2, 1] {
            _ = view.prepareScale(.init(percent: 100, backing: density))
            view.replaceTheme(theme(scale: density, image: icon(pixels: Int(ceil(12 * density)))))
            view.updateNow()
            XCTAssertEqual(try width("label"), label, accuracy: 1)
            XCTAssertEqual(try width("next"), button, accuracy: 2)
        }
    }

    func testPaletteSwitchWithUnchangedIconSizesDoesNotRemeasure() throws {
        let retina = icon(pixels: 48)
        let view = try probeView(theme(scale: 2, image: retina))
        let measures = view.text.layouts
        var dark = LoomTheme.dark
        dark.images = { $0 == "icon.archiveScaleProbe" ? retina : nil }
        dark.imageScale = 2
        view.replaceTheme(dark)
        view.updateNow()
        XCTAssertEqual(view.text.layouts, measures)
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "icon"))).size, CGSize(width: 24, height: 24))
    }
}
