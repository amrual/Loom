import AppKit
import XCTest
import LoomCompiler
import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class RasterSpaceAndColorHelpersTests: XCTestCase {
    private func rgba(_ color: CGColor) -> [CGFloat] {
        guard let converted = color.converted(to: LoomRasterSpace.sRGB, intent: .defaultIntent, options: nil),
              let components = converted.components else { return [] }
        return components
    }

    private func mountedSwitchTrack(tint: String) throws -> [CGFloat] {
        let view = try openPage("VStack { Toggle(value: true).id(\"switch\").tint(\"\(tint)\") }", width: 200, height: 100, encoded: true)
        let window = makeWindow(view)
        window.orderFrontRegardless()
        defer { window.contentView = nil; window.close() }
        view.updateNow()
        let toggle = try XCTUnwrap(view.element(id: "switch"))
        XCTAssertEqual(toggle.kind, .toggle)
        var layers = Array(view.attachmentLayers(id: toggle.style.id).reversed())
        while let layer = layers.popLast() {
            if let color = layer.backgroundColor, layer.cornerRadius > 0, layer.shadowOpacity == 0 {
                return rgba(color).map { ($0 * 255).rounded() }
            }
            if let children = layer.sublayers { layers.append(contentsOf: children.reversed()) }
        }
        XCTFail("Missing mounted switch track")
        return []
    }

    func testRasterSpaceContextAndChromaticDetection() throws {
        XCTAssertEqual(LoomRasterSpace.sRGB.name, CGColorSpace.sRGB)
        XCTAssertTrue(LoomRasterSpace.canonical(nil) === LoomRasterSpace.sRGB)
        XCTAssertTrue(LoomRasterSpace.canonical(CGColorSpaceCreateDeviceGray()) === LoomRasterSpace.sRGB)
        XCTAssertTrue(LoomRasterSpace.canonical(LoomRasterSpace.sRGB) === LoomRasterSpace.sRGB)
        let profile = try XCTUnwrap(CGColorSpace(name: CGColorSpace.displayP3)?.copyICCData()), spaces = try (0..<2).map { _ in try XCTUnwrap(CGColorSpace(iccData: profile)) }
        XCTAssertEqual(spaces[0], spaces[1])
        XCTAssertTrue(LoomRasterSpace.canonical(spaces[0]) === LoomRasterSpace.canonical(spaces[1]))

        XCTAssertNil(LoomRasterSpace.context(width: 0, height: 10, space: LoomRasterSpace.sRGB))
        let ctx = try XCTUnwrap(LoomRasterSpace.context(width: 12, height: 8, space: LoomRasterSpace.sRGB))
        XCTAssertEqual(ctx.width, 12)
        XCTAssertEqual(ctx.height, 8)
        XCTAssertEqual(ctx.bitsPerComponent, 8)
        XCTAssertEqual(ctx.bytesPerRow, LoomBitmap.rowBytes(12))
        XCTAssertEqual(ctx.bitmapInfo.rawValue, LoomBitmap.bgra)
        XCTAssertEqual(ctx.colorSpace?.name, CGColorSpace.sRGB)

        XCTAssertFalse(LoomRasterSpace.isChromatic(LoomTheme.rgb(0x808080)))
        XCTAssertTrue(LoomRasterSpace.isChromatic(LoomTheme.rgb(0xFF1010)))

        ctx.setFillColor(LoomTheme.rgb(0x808080))
        ctx.fill(CGRect(x: 0, y: 0, width: 12, height: 8))
        let grayImage = try XCTUnwrap(ctx.makeImage())
        XCTAssertFalse(LoomRasterSpace.isChromatic(grayImage))

        ctx.setFillColor(LoomTheme.rgb(0xFF1010))
        ctx.fill(CGRect(x: 0, y: 0, width: 12, height: 8))
        let redImage = try XCTUnwrap(ctx.makeImage())
        XCTAssertTrue(LoomRasterSpace.isChromatic(redImage))
    }

    func testChangingScaleAndColourSpaceTogetherRerastersText() throws {
        TextLayer.drawsIntoStores = false
        defer { TextLayer.drawsIntoStores = true }
        let view = try openPage("VStack { Text(\"Grey text\").color(.secondary).id(\"text\") }", width: 200, height: 100)
        let window = makeWindow(frame: view.frame, deferred: true)
        defer { window.close() }
        window.colorSpace = .sRGB
        window.contentView = view
        view.updateNow()
        _ = view.prepareScale(.init(percent: 100, backing: window.backingScaleFactor + 1))
        view.updateNow()
        XCTAssertTrue(view.renderer.space === LoomRasterSpace.sRGB)

        window.colorSpace = .displayP3
        view.viewDidChangeBackingProperties()
        view.updateNow()
        let layer = try XCTUnwrap(view.attachmentLayer(id: "text"))
        XCTAssertEqual(layer.contentsScale, window.backingScaleFactor)
        XCTAssertEqual(view.renderer.space.name, CGColorSpace.displayP3)
        XCTAssertEqual(layer.contents.map { ($0 as! CGImage).colorSpace?.name } ?? nil, CGColorSpace.displayP3)
    }

    func testThemeRGBMaskGradientsAndColorHelpers() throws {
        let baseBlack = LoomTheme.rgb(0)
        let copied35 = try XCTUnwrap(baseBlack.copy(alpha: 0.35))
        let direct35 = LoomTheme.rgb(0, 0.35)
        XCTAssertEqual(rgba(direct35), rgba(copied35))

        XCTAssertTrue(TextLayer.sameInk(LoomTheme.rgb(0x112233), LoomTheme.rgb(0x112233)))
        XCTAssertFalse(TextLayer.sameInk(LoomTheme.rgb(0x112233), LoomTheme.rgb(0x112244)))

        XCTAssertEqual(try mountedSwitchTrack(tint: "#FFFFFF"), rgba(LoomTheme.rgb(0x8a8a8a)).map { ($0 * 255).rounded() })
        XCTAssertEqual(try mountedSwitchTrack(tint: "#3390EC"), rgba(LoomTheme.rgb(0x3390EC)).map { ($0 * 255).rounded() })

        let glassKey = LoomBakedGlassKey(dark: false, fill: [1, 1, 1, 0.97], radius: 10, scale: 2, shadow: false, border: true)
        XCTAssertEqual(glassKey.side, 37)
        XCTAssertEqual(glassKey.pixelSize, 74)
        XCTAssertEqual(glassKey.rect, CGRect(x: 8, y: 8, width: 21, height: 21))
        XCTAssertEqual(glassKey.contentsCenter, CGRect(x: 18.0 / 37, y: 18.0 / 37, width: 1.0 / 37, height: 1.0 / 37))
        let glassImg = try XCTUnwrap(LoomBakedGlass.image(glassKey))
        XCTAssertEqual(glassImg.width, glassImg.height)
        XCTAssertGreaterThan(glassImg.width, 0)
    }

    func testTintedImageShaderPackAndTextRasterHelpers() throws {
        let srcCtx = try XCTUnwrap(LoomRasterSpace.context(width: 8, height: 8, space: LoomRasterSpace.sRGB))
        srcCtx.setFillColor(LoomTheme.rgb(0xFFFFFF))
        srcCtx.fill(CGRect(x: 0, y: 0, width: 8, height: 8))
        let srcImage = try XCTUnwrap(srcCtx.makeImage())
        let tinted = try XCTUnwrap(ImageLayer.tinted(srcImage, LoomTheme.rgb(0x00AAFF)))
        XCTAssertEqual(tinted.width, 8)
        XCTAssertEqual(tinted.height, 8)

        let shaderCtx = try XCTUnwrap(LoomShaderState.context(16, 16))
        XCTAssertEqual(shaderCtx.width, 16)
        XCTAssertEqual(shaderCtx.colorSpace?.name, CGColorSpace.sRGB)
    }
}
