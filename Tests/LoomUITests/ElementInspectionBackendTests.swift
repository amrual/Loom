import AppKit
import LoomCompiler
import LoomCore
@testable import LoomTools
@_spi(LoomTools) @testable import LoomUI
import XCTest

final class ElementInspectionBackendTests: XCTestCase {
    @MainActor func testNativeProbeShapesTextAndKeepsSecureDetailsOutOfTheResult() throws {
        let document = try LoomCompiler.compile("""
        VStack {
            Text("A long caption that cannot fit").frame(width: 20, height: 18).lineLimit(1).id("caption")
            TextField("Code").secure().accessibility(label: "private label").id("field")
        }
        """)
        let view = openPage(document: document, context: LoomUIContext(theme: .light, localize: { $0 }),
                            frame: CGRect(x: 0, y: 0, width: 200, height: 80), trust: .app)
        let caption = try XCTUnwrap(view.agentTree(limit: 400, details: true, element: "caption", question: "truncated?", tokens: 2000).first)
        XCTAssertEqual(caption["why"] as? String, "Text exceeds the available width at the configured line limit.")
        XCTAssertEqual((caption["frame"] as? [Int])?[2], 20)
        let field = try XCTUnwrap(view.agentTree(limit: 400, details: true, element: "field", question: "size?", tokens: 2000).first)
        XCTAssertEqual(field["secure"] as? Bool, true)
        XCTAssertNil(field["label"])
    }

    private func directPage(_ source: String) throws -> LoomMacPageView {
        let app = LoomApplicationPage(id: "tools", document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 200, height: 200), trust: .app)
        addTeardownBlock { app.page?.close() }
        app.platformView.updateNow()
        return try XCTUnwrap(app.platformView as? LoomMacPageView)
    }

    @MainActor func testToolsTapAnElementOfADirectPageByItsIdOrItsText() throws {
        let page = try directPage(#"""
        state tapped = ""
        state on = false
        state point = 0
        ScrollView { VStack(spacing: 0) {
            for row in ["a", "b", "c"] key row {
                let title = "Row \(row)"
                Group { if row != "" { HStack { Text(title).id(row) }.frame(width: 100, height: 20).id("row:\(row)").onTap { tapped = row } } }.hidden(row == "a")
            }
            Toggle(isOn: $on).id("switch")
            Rect().frame(width: 40, height: 20).id("spot").onTap { point = x }
            Button("Off") { tapped = "off" }.id("off").disabled(true)
            Text("Gone").id("gone").onTap { tapped = "gone" }.opacity(0)
            Text("Wait").id("wait").onTap { tapped = "wait" }.busy(true)
            Text("Plain").id("plain")
            TextField("Code", text: $tapped).secure().id("code").frame(width: 80, height: 20)
        } }
        """#)
        func value(_ name: String) -> Value? { page.updateNow(); return page.value(of: name) }
        let view: any LoomPageView = page
        let labels = view.elements(where: { $0.style.text.hasPrefix("Row ") })
        XCTAssertEqual(labels.map { $0.parent?.style.id }, ["row:b", "row:c"])
        let label = try XCTUnwrap(view.element(withId: "b"))
        XCTAssertEqual(sequence(first: label, next: \.parent).map(\.kind), [.text, .hstack, .conditional, .group, .bind, .group, .forEach, .vstack, .scroll])
        XCTAssertEqual(view.agentTree(limit: 20).first { $0["id"] as? String == "b" }?["depth"] as? Int, 3)
        XCTAssertEqual(view.agentTree(limit: 20, details: true).first { $0["id"] as? String == "a" }?["visible"] as? Bool, false)
        let center = CGPoint(x: label.frame.midX, y: label.frame.midY)
        XCTAssertEqual(view.deepestElement(at: center, where: { $0.style.id == "row:b" })?.parent?.kind, .conditional)
        XCTAssertFalse(page.automationTap("row a"))
        var target = view.findTappable("row b")
        weak var enclosing = target?.parent
        XCTAssertEqual(enclosing?.kind, .conditional)
        target = nil
        XCTAssertNil(enclosing)
        XCTAssertTrue(page.automationTap("row b"))
        XCTAssertEqual(value("tapped"), .string("b"))
        XCTAssertTrue(page.automationTap("row:c"))
        XCTAssertEqual(value("tapped"), .string("c"))
        XCTAssertTrue(page.automationTap("switch"))
        XCTAssertEqual(value("on"), .bool(true))
        XCTAssertTrue(page.automationTap("switch"))
        XCTAssertEqual(value("on"), .bool(false))
        XCTAssertTrue(page.automationTap("spot"))
        XCTAssertEqual(value("point"), .double(20))
        for name in ["off", "gone", "wait", "plain", "nobody"] { XCTAssertFalse(page.automationTap(name), name) }
        XCTAssertEqual(value("tapped"), .string("c"))
        XCTAssertEqual(page.runtime.userActions, 0)
    }

    @MainActor func testToolsTypeIntoAFieldOfADirectPageButNotIntoASecretOne() throws {
        let page = try directPage("""
        state name = "Ada"
        state heard = ""
        VStack {
            TextField("Name", text: $name).frame(width: 100, height: 20).id("name").onChange { heard = newValue }
            TextField("Locked", text: $name).frame(width: 100, height: 20).id("locked").disabled(true)
            TextField("Key").secure().secretField("key").frame(width: 100, height: 20).id("key")
            Text(name).id("text")
        }
        """)
        XCTAssertTrue(page.automationType(" L", into: "name"))
        page.updateNow()
        XCTAssertEqual(page.value(of: "name"), .string("Ada L"))
        XCTAssertEqual(page.value(of: "heard"), .string("Ada L"))
        for name in ["locked", "key", "text", "nobody"] { XCTAssertFalse(page.automationType("x", into: name), name) }
        XCTAssertEqual(page.value(of: "name"), .string("Ada L"))
    }

    @MainActor func testADirectPageIsRecordedAndReplayedFrameByFrame() throws {
        let page = try directPage("state title = \"first\"\nText(title).id(\"name\").frame(width: 80, height: 20)")
        let trace = try LoomRecording(document: page.session.document, context: LoomUIContext(theme: .light, localize: { $0 }), registry: LoomLibraries(), trust: .app,
                                      scenario: LoomScenario(), seconds: 2, live: true)
        try trace.attach(page)
        XCTAssertThrowsError(try trace.attach(page))
        page.set("title", .string("second"))
        page.updateNow()
        XCTAssertEqual(trace.summary["frames"] as? Int, 2)
        let replay = try trace.replay(1)
        XCTAssertEqual(replay["matched"] as? Bool, true, "\(replay)")
        XCTAssertEqual(replay["geometryMatched"] as? Bool, true)
        XCTAssertEqual((replay["state"] as? [String: Any])?["title"] as? String, "xxxxxx")
        trace.detach()
        XCTAssertNil(page.traceFrame)
    }

    @MainActor func testAPictureOfADirectPageIsDrawnWithoutAWindow() throws {
        let page = try directPage("ZStack(alignment: .topLeading) { Rect().background(\"#ff0000\").frame(width: 100, height: 50) }.frame(width: 200, height: 200, alignment: .topLeading)")
        page.backgroundToken = "clear"
        let image = NSBitmapImageRep(cgImage: try XCTUnwrap(page.snapshotImage(scale: 2)))
        XCTAssertEqual([image.pixelsWide, image.pixelsHigh], [400, 400])
        XCTAssertEqual(image.colorAt(x: 100, y: 50)?.redComponent ?? 0, 1, accuracy: 0.1)
        XCTAssertEqual(image.colorAt(x: 100, y: 50)?.alphaComponent, 1)
        XCTAssertEqual(image.colorAt(x: 300, y: 50)?.alphaComponent, 0)
    }
}
