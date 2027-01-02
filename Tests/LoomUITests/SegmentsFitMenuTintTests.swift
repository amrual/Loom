import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class SegmentsFitMenuTintTests: XCTestCase {
    private func hosted(_ source: String, width: CGFloat = 600) throws -> (LoomMacPageView, NSWindow) {
        let doc = try LoomCompiler.compile(source)
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: width, height: 200))
        let view = openPage(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: width, height: 200))
        window.contentView = view
        view.updateNow()
        addTeardownBlock { window.contentView = nil }
        return (view, window)
    }

    func testFitSizesTitlesOnlySegmentsToTheirContentWithoutTheFloor() throws {
        let (v, _) = try hosted("""
        VStack(alignment: .leading) {
            Segments(titles: ["A", "B"], selected: 0).id("plain")
            Segments(titles: ["A", "B"], selected: 0, fit: true).id("fit")
        }
        """)
        let plain = try XCTUnwrap(v.element(id: "plain"))
        let fit = try XCTUnwrap(v.element(id: "fit"))
        let widths = ["A", "B"].map { ceil(v.text.box(for: TextKey(text: $0, font: FontSpec(size: 14, weight: "medium"), lineLimit: 1, align: .start, strike: false, underline: false)).size.width) + 32 }
        let content = widths.reduce(6, +)
        XCTAssertEqual(plain.frame.width, 2 * 68 + 6)
        XCTAssertEqual(fit.frame.width, content)
        XCTAssertLessThan(fit.frame.width, plain.frame.width)
        XCTAssertEqual((try segmentSelection(v, "fit")).slots.map(\.width), widths)
    }

    func testATintedGlassDrawsWhiteTitlesAndAWhitePillAtFifteenPercent() throws {
        let (v, _) = try hosted("""
        state tint = nil
        VStack(alignment: .leading) {
            Segments(titles: ["One", "Two"], selected: 0).glass(tint: tint, tintAlpha: 0.88).id("s")
        }
        """)
        func pillColor() throws -> CGColor {
            let frame = try XCTUnwrap(segmentSelection(v, "s").frame)
            func pill(in layer: CALayer) -> CALayer? {
                if layer.backgroundColor != nil, layer.cornerRadius > 0, layer.bounds.size == frame.size { return layer }
                return layer.sublayers?.lazy.compactMap { pill(in: $0) }.first
            }
            let layer = try XCTUnwrap(v.attachmentLayers(id: "s").lazy.compactMap { pill(in: $0) }.first)
            return try XCTUnwrap(layer.backgroundColor)
        }
        XCTAssertEqual(try pillColor().alpha, 0.075, accuracy: 0.001)
        v.runtime.set("tint", .string("#3B4F7A"))
        v.updateNow()
        let tinted = try XCTUnwrap(pillColor().converted(to: CGColorSpace(name: CGColorSpace.sRGB)!, intent: .defaultIntent, options: nil))
        XCTAssertEqual(tinted.alpha, 0.15, accuracy: 0.001)
        XCTAssertEqual(tinted.components?[0] ?? 0, 1, accuracy: 0.001)
        XCTAssertEqual(tinted.components?[2] ?? 0, 1, accuracy: 0.001)
        v.runtime.set("tint", .null)
        v.updateNow()
        XCTAssertEqual(try pillColor().alpha, 0.075, accuracy: 0.001)
    }

    func testRetainedSegmentActionsCheckTheCurrentOptions() throws {
        let (view, _) = try hosted("""
        state titles = ["All", "Missed", "Outgoing"]
        state filter = 0
        Segments(titles: titles, binding: $filter).id("s")
        """)
        let element = try XCTUnwrap(view.element(id: "s"))
        let outgoing = try XCTUnwrap(spokenActions(view, element).last?.handler)
        view.runtime.set("titles", .list([.string("All"), .string("Missed")]))
        view.updateNow()
        XCTAssertFalse(outgoing())
        XCTAssertEqual(view.runtime.value(of: "filter")?.asInt, 0)
        view.runtime.set("titles", .list([.string("All"), .string("Missed"), .string("Incoming")]))
        view.updateNow()
        XCTAssertFalse(outgoing())
        XCTAssertEqual(spokenActions(view, element).last?.handler?(), true)
        XCTAssertEqual(view.runtime.value(of: "filter")?.asInt, 2)
    }

    func testOverflowingSegmentsOwnHorizontalSwipes() throws {
        let source = """
        VStack(alignment: .leading) {
            Segments(titles: ["Posts", "Media", "Files", "Links", "Voice", "Music", "Groups"], selected: 0, fit: true).id("s")
        }
        """
        let (narrow, _) = try hosted(source, width: 260)
        let (wide, _) = try hosted(source, width: 900)
        func center(_ v: LoomMacPageView) throws -> NSPoint {
            let frame = v.absoluteFrame(try XCTUnwrap(v.element(id: "s")))
            return v.convert(NSPoint(x: frame.midX, y: frame.midY), to: nil)
        }
        XCTAssertTrue(narrow.ownsHorizontalSwipe(atWindowPoint: try center(narrow), edgeZone: { _ in 0 }))
        XCTAssertFalse(wide.ownsHorizontalSwipe(atWindowPoint: try center(wide), edgeZone: { _ in 0 }))
    }
}
