import CLoomMacDisplay
import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class OffMainShapingTests: XCTestCase {
    private func make(_ source: String) throws -> (LoomMacPageView, NSWindow) {
        let view = try openPage(source, width: 320, height: 400, encoded: true)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        return (view, window)
    }

    private func settle(_ view: LoomMacPageView) {
        let limit = Date().addingTimeInterval(3)
        while view.hasPendingUpdate, Date() < limit {
            RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.001))
        }
        XCTAssertFalse(view.hasPendingUpdate)
    }

    private func text(_ view: LoomMacPageView, id: String) -> (Element, CALayer)? {
        guard let e = view.element(id: id), let layer = view.attachmentLayers(id: id).first else { return nil }
        return (e, layer)
    }

    private let source = """
    state info = "SMS sent. We will call you in 1:30"
    state rows = 1
    VStack(spacing: 8, alignment: .leading) {
        Text(info).id("info").color(.secondary).padding(h: 10)
        for i in range(rows) key i { Text("Row \\(i)").id("row\\(i)") }
        Spacer()
    }.padding(10)
    """

    func testSourceUpdateShapesOffMainAndRendersTheNewText() throws {
        let (view, window) = try make(source)
        defer { window.close() }
        let before = TextRasterizer.shared.rendered
        view.runtime.set("info", .string("SMS sent. We will call you in 1:29"))
        XCTAssertTrue(view.hasPendingUpdate)
        settle(view)
        guard let (e, layer) = text(view, id: "info") else { return XCTFail("no text layer") }
        XCTAssertEqual(view.text.box(e, maxWidth: e.frame.width).string as String?, "SMS sent. We will call you in 1:29")
        XCTAssertTrue(view.attachmentLayers(id: "info").lazy.compactMap(LoomMacKeptPaint).compactMap { ($0 as? PaintedText)?.box ?? ($0 as? (LiveTextLayer, TextBox))?.1 }.first === view.text.box(e, maxWidth: e.frame.width))
        XCTAssertTrue(layer.contents != nil || layer.sublayers?.contains { $0.contents != nil } == true)
        XCTAssertEqual(TextRasterizer.shared.rendered, before, "the new text was rasterized off the main thread")
    }

    func testOffMainResultMatchesSynchronousUpdate() throws {
        let (a, wa) = try make(source)
        let (b, wb) = try make(source)
        defer { wa.close(); wb.close() }
        for v in [a, b] {
            v.runtime.set("info", .string("A much longer text that wraps onto a second line in this narrow column, 1:29"))
            v.runtime.set("rows", .int(3))
        }
        settle(a)
        b.updateNow()
        for id in ["info", "row0", "row1", "row2"] {
            guard let (ea, la) = text(a, id: id), let (eb, lb) = text(b, id: id) else { return XCTFail("missing \(id)") }
            XCTAssertEqual(ea.frame, eb.frame, id)
            XCTAssertEqual(la.frame, lb.frame, id)
            XCTAssertEqual(a.text.box(ea, maxWidth: ea.frame.width).string as String?, b.text.box(eb, maxWidth: eb.frame.width).string as String?, id)
        }
    }

    func testScrollDuringDeferredUpdateCompletesItFirst() throws {
        let (view, window) = try make(source)
        defer { window.close() }
        view.runtime.set("info", .string("Changed while scrolling"))
        view.runtime.set("rows", .int(0))
        RunLoop.current.run(mode: .default, before: Date())
        view.updateNow()
        XCTAssertEqual(text(view, id: "info").flatMap { view.text.box($0.0, maxWidth: $0.0.frame.width) }?.string as String?, "Changed while scrolling")
        XCTAssertNil(text(view, id: "row0"))
        settle(view)
    }

    func testDeferredUpdateReleasesTheView() throws {
        weak var weakView: LoomMacPageView?
        try autoreleasepool {
            let (view, window) = try make(source)
            weakView = view
            view.runtime.set("info", .string("Closing"))
            RunLoop.current.run(mode: .default, before: Date())
            window.contentView = nil
            window.close()
        }
        let limit = Date().addingTimeInterval(2)
        while weakView != nil, Date() < limit { RunLoop.current.run(mode: .default, before: Date().addingTimeInterval(0.01)) }
        XCTAssertNil(weakView)
    }
}
