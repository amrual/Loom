import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class SamplingAndSnapTests: LoomUITestCase {
    private final class LayerHost: LoomHostedLayer {
        let layer = CALayer()
        func update(_ element: LoomMediaSlot, size: CGSize, scale: CGFloat, space: CGColorSpace, theme: LoomTheme) {}
    }

    private func ramp() throws -> CGImage {
        let ctx = try XCTUnwrap(LoomShaderState.context(2, 1))
        ctx.setFillColor(NSColor.black.cgColor)
        ctx.fill(CGRect(x: 0, y: 0, width: 1, height: 1))
        ctx.setFillColor(NSColor.white.cgColor)
        ctx.fill(CGRect(x: 1, y: 0, width: 1, height: 1))
        return try XCTUnwrap(ctx.makeImage())
    }

    func testSamplingSwitchesStretchedImagePixelsAndRestoresTheDefault() throws {
        guard #available(macOS 10.15, *) else { throw XCTSkip("Metal readback requires macOS 10.15") }
        let image = try ramp()
        var theme = LoomTheme.light
        theme.images = { $0 == "ramp" ? image : nil }
        let document = try Document(data: LoomCompiler.compile("""
        state mode = "nearest"
        ZStack {
            Image("ramp").contentMode("stretch").frame(width: 40, height: 4).sampling(mode).id("ramp")
        }.frame(width: 40, height: 4)
        """).encoded())
        let size = CGSize(width: 40, height: 4)
        let view = openPage(document: document, theme: theme, frame: CGRect(origin: .zero, size: size))
        view.backgroundToken = "clear"
        view.updateNow()
        let layer = try XCTUnwrap(view.attachmentLayer(id: "ramp"))
        let probe = try SurfacePixelProbe(size: size, scale: 1)
        probe.root.addSublayer(try XCTUnwrap(view.layer))
        func row() throws -> [UInt8] {
            let pixels = try probe.pixels()
            return (0..<40).map { pixels[(2 * 40 + $0) * 4 + 1] }
        }
        XCTAssertEqual(layer.magnificationFilter, .nearest)
        let nearest = try row()
        XCTAssertEqual(Set(nearest), [0, 255])
        XCTAssertEqual(nearest[19], 0)
        XCTAssertEqual(nearest[20], 255)
        view.runtime.set("mode", .string("linear"))
        view.updateNow()
        let linear = try row()
        XCTAssertGreaterThan(Set(linear).count, 10)
        XCTAssertLessThan(linear[15], linear[20])
        XCTAssertLessThan(linear[20], linear[25])
        view.runtime.set("mode", .string("trilinear"))
        view.updateNow()
        XCTAssertEqual(layer.minificationFilter, .trilinear)
        XCTAssertEqual(layer.magnificationFilter, .linear)
        view.runtime.set("mode", .string("nearest"))
        view.updateNow()
        XCTAssertEqual(try row(), nearest)
        view.runtime.set("mode", .string(""))
        view.updateNow()
        XCTAssertEqual(layer.minificationFilter, .linear)
        XCTAssertEqual(layer.magnificationFilter, .linear)
        XCTAssertEqual(try row(), linear)
    }

    func testSamplingReachesHostedMediaLayersAndIsReleasedWithThem() throws {
        let host = LayerHost()
        let document = try Document(data: LoomCompiler.compile("""
        state shown = true
        ZStack {
            if shown { Media("paint:ramp").frame(width: 40, height: 20).sampling("nearest").id("media") }
        }.frame(width: 40, height: 20)
        """).encoded())
        let view = openPage(document: document, frame: CGRect(x: 0, y: 0, width: 40, height: 20), layers: { _ in host }, trust: .app)
        keepWindow(view, deferred: true)
        view.updateNow()
        XCTAssertNotNil(host.layer.superlayer)
        XCTAssertEqual(host.layer.minificationFilter, .nearest)
        XCTAssertEqual(host.layer.magnificationFilter, .nearest)
        view.runtime.set("shown", .bool(false))
        view.updateNow()
        XCTAssertNil(host.layer.superlayer)
        XCTAssertEqual(host.layer.minificationFilter, .linear)
        XCTAssertEqual(host.layer.magnificationFilter, .linear)
    }

    func testPixelSnapFalseKeepsFractionalFramesAndExactCentring() throws {
        let view = try openPage("""
        state snap = false
        VStack(spacing: 0) {
            ZStack { Rect().fill("blue").frame(width: 82.796, height: 52.5).pixelSnap(snap).id("card") }.frame(width: 120, height: 80)
            HStack { Rect().fill("red").frame(width: 20, height: 7.3).pixelSnap(snap).id("row") }.frame(width: 120, height: 10)
        }
        """, width: 120, height: 90, encoded: true)
        keepWindow(view, deferred: true)
        view.updateNow()
        let card = try XCTUnwrap(view.element(id: "card"))
        let row = try XCTUnwrap(view.element(id: "row"))
        for scale: CGFloat in [1, 2] {
            _ = view.prepareScale(.init(percent: 100, backing: scale))
            view.runtime.set("snap", .bool(false))
            view.updateNow()
            var layer = try XCTUnwrap(view.attachmentLayer(id: "card"))
            XCTAssertEqual(layer.bounds.width, 82.796, accuracy: 0.0001)
            XCTAssertEqual(layer.bounds.height, 52.5, accuracy: 0.0001)
            XCTAssertEqual(view.rect(of: card).minX, (120 - 82.796) / 2, accuracy: 0.0001)
            XCTAssertEqual(view.rect(of: card).minY, (80 - 52.5) / 2, accuracy: 0.0001)
            XCTAssertEqual(view.rect(of: row).minY - 80, (10 - 7.3) / 2, accuracy: 0.0001)
            view.runtime.set("snap", .bool(true))
            view.updateNow()
            layer = try XCTUnwrap(view.attachmentLayer(id: "card"))
            XCTAssertEqual(layer.bounds.width, 83, accuracy: 0.0001)
            XCTAssertEqual(view.rect(of: card).minX, 18, accuracy: 0.0001)
            XCTAssertEqual(view.rect(of: row).minY - 80, 1, accuracy: 0.0001)
        }
    }
}
