import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class FramedMedia: LoomHostFramedControl {
    let view = NSView(frame: NSRect(x: 10, y: 20, width: 30, height: 40))
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
}

final class RootResizeTests: XCTestCase {
    private func host(_ source: String, size: NSSize = NSSize(width: 300, height: 200)) throws -> (LoomMacPageView, NSWindow, FramedMedia) {
        let media = FramedMedia()
        let view = openPage(document: try LoomCompiler.compile(source), frame: NSRect(origin: .zero, size: size), trust: .app)
        view.media = { _, _ in media }
        let window = makeWindow(view, deferred: true)
        view.updateNow()
        return (view, window, media)
    }

    @MainActor func testAResizeThatMovesNoDrawnElementOnlyResizesTheHostLayers() throws {
        let (view, window, media) = try host("""
        ZStack(alignment: .topLeading) {
            Media("slot").frame(width: 0, height: 0)
            Rect().fill("#ff0000").frame(width: 40, height: 30).offset(x: 20, y: 10).aboveNatives().id("mark")
        }.fillWidth().fillHeight()
        """)
        defer { window.close() }
        let renders = view.renderPasses
        let mark = try XCTUnwrap(view.element(id: "mark"))
        let layer = try XCTUnwrap(view.attachmentLayer(id: "mark"))
        for width in [320, 360, 280] as [CGFloat] {
            view.setFrameSize(NSSize(width: width, height: 240))
            XCTAssertEqual(view.renderPasses, renders)
            XCTAssertEqual(view.display.upperRoot.frame, view.bounds)
            XCTAssertEqual(view.content.frame, view.bounds)
            XCTAssertEqual(view.rect(of: mark), CGRect(x: 20, y: 10, width: 40, height: 30))
            XCTAssertEqual(layer.bounds.size, CGSize(width: 40, height: 30))
            XCTAssertEqual(media.view.frame, NSRect(x: 10, y: 20, width: 30, height: 40), "a host-framed native keeps the frame its host gave it")
        }
    }

    @MainActor func testAResizeThatChangesADrawnElementStillRenders() throws {
        let (view, window, _) = try host("""
        ZStack(alignment: .topLeading) {
            Media("slot").frame(width: 0, height: 0)
            Rect().fill("#ff0000").fillWidth().frame(height: 30).id("bar")
        }.fillWidth().fillHeight()
        """)
        defer { window.close() }
        let renders = view.renderPasses
        view.setFrameSize(NSSize(width: 360, height: 200))
        XCTAssertGreaterThan(view.renderPasses, renders)
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "bar"))).width, 360)
    }

    @MainActor func testAResizeThatShiftsAContainerStillRenders() throws {
        let (view, window, _) = try host("""
        ZStack(alignment: .center) {
            ZStack { Rect().fill("#00ff00").frame(width: 20, height: 20).id("dot") }
        }.fillWidth().fillHeight()
        """)
        defer { window.close() }
        let renders = view.renderPasses
        view.setFrameSize(NSSize(width: 400, height: 200))
        XCTAssertGreaterThan(view.renderPasses, renders)
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "dot"))).midX, 200)
    }

    @MainActor func testANativeThatAppKitAutoresizesIsStillPlacedByTheEngine() throws {
        let (view, window, media) = try host("""
        ZStack(alignment: .topLeading) {
            Media("slot").frame(width: 0, height: 0)
        }.fillWidth().fillHeight()
        """)
        defer { window.close() }
        media.view.autoresizingMask = [.width]
        let renders = view.renderPasses
        view.setFrameSize(NSSize(width: 360, height: 200))
        XCTAssertGreaterThan(view.renderPasses, renders, "AppKit moved a native, so the update takes the full path")
    }

    func testLayoutPlansReuseAResultOnlyForTheSameArguments() throws {
        let document = try LoomCompiler.compile("""
        state plan = nil
        state calls = 0
        on width(w, gap) {
            calls = calls + 1
            plan = ["width": w - gap, "calls": calls]
        }
        Rect()
        """)
        let plan = LoomLayoutPlan(document: document, reusesResults: true)
        XCTAssertEqual(plan.evaluate("width", [.double(100), .double(10)]).dimension("width"), 90)
        XCTAssertEqual(plan.evaluate("width", [.double(100), .double(10)]).dimension("calls"), 1)
        XCTAssertEqual(plan.evaluate("width", [.double(120), .double(10)]).dimension("width"), 110)
        XCTAssertEqual(plan.evaluate("width", [.double(120), .double(10)]).dimension("calls"), 2)
        let fresh = LoomLayoutPlan(document: document)
        XCTAssertEqual(fresh.evaluate("width", [.double(100), .double(10)]).dimension("calls"), 1)
        XCTAssertEqual(fresh.evaluate("width", [.double(100), .double(10)]).dimension("calls"), 2)
    }
}
