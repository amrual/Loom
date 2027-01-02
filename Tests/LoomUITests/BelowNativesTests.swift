import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class BelowNativesTests: LoomUITestCase {
    private func makeView(_ source: String) throws -> LoomMacPageView {
        let view = try openPage(source, width: 300, height: 200, trust: .app)
        view.backgroundToken = "clear"
        view.media = { _, _ in EmptyControl() }
        keepWindow(view, deferred: true)
        view.updateNow()
        CATransaction.flush()
        return view
    }

    private let scene = """
    state under = true
    ZStack(alignment: .topLeading) {
        Rect().background("#336699").fillWidth().fillHeight().belowNatives(under).id("backdrop")
        Media("box").frame(width: 100, height: 80).margin(leading: 20, top: 30).id("video")
        Rect().background("#ff0000").frame(width: 40, height: 40).margin(leading: 150, top: 50).id("over")
    }
    """

    private func lowerLayers(_ view: LoomMacPageView) throws -> Int {
        view.display.lowerRoot.sublayers?.count ?? 0
    }

    func testContentOfAScrollStaysInItsPlaneOnBothPages() throws {
        let box = "Rect().fill(\"#336699\").frame(width: 50, height: 50).belowNatives()"
        for (source, lowers) in [(box, true), ("ScrollView { \(box) }.fillWidth().fillHeight()", false), ("ScrollView(.horizontal) { \(box) }.fillWidth()", false)] {
            let document = try LoomCompiler.compile("VStack { \(source) }")
            for choice in ["off", "planes"] {
                var context = LoomUIContext(theme: .light, localize: { $0 })
                context.platform.directPage = choice
                let app = LoomApplicationPage(id: "planes", document: document, context: context, initialState: [:], frame: CGRect(x: 0, y: 0, width: 200, height: 200), trust: .app)
                defer { app.page?.close() }
                keepWindow(app.platformView, deferred: true)
                app.startSources()
                app.platformView.updateNow()
                let lower = try XCTUnwrap(app.platformView as? LoomMacPageView).display.lowerRoot
                XCTAssertEqual(lower.sublayers?.isEmpty == false, lowers, "\(choice) \(source)")
            }
        }
    }

    func testAnAboveNativesViewKeepsItsPlaneWhenBothAreSet() throws {
        let view = try makeView("""
        ZStack(alignment: .topLeading) {
            Rect().background("#336699").frame(width: 50, height: 50).aboveNatives().belowNatives().id("both")
            Media("box").frame(width: 100, height: 80).id("video")
        }
        """)
        XCTAssertEqual(try lowerLayers(view), 0)
        XCTAssertTrue(view.display.hasUpperContent)
    }

    func testTheSnapshotDrawsTheBelowPlane() throws {
        let view = try makeView(scene)
        XCTAssertGreaterThan(try lowerLayers(view), 0)
        let image = try XCTUnwrap(view.snapshotImage(scale: 1))
        let width = image.width
        let ctx = try XCTUnwrap(CGContext(data: nil, width: width, height: image.height, bitsPerComponent: 8, bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: width, height: image.height))
        let data = try XCTUnwrap(ctx.makeImage()?.dataProvider?.data) as Data
        let x = width * 5 / 6
        let y = image.height / 6
        let offset = y * ctx.bytesPerRow + x * 4
        XCTAssertEqual(Int(data[offset]), 0x33, accuracy: 3)
        XCTAssertEqual(Int(data[offset + 1]), 0x66, accuracy: 3)
        XCTAssertEqual(Int(data[offset + 2]), 0x99, accuracy: 3)
    }
}
