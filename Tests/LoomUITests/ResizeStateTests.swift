import CLoomMacDisplay
import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ResizeStateTests: XCTestCase {
    private func makeView(_ source: String) throws -> LoomMacPageView {
        openPage(document: try LoomCompiler.compile(source), frame: NSRect(x: 0, y: 0, width: 300, height: 400))
    }

    private func renderedText(_ view: LoomMacPageView) -> String? {
        view.attachmentLayers(id: "size").lazy.compactMap(LoomMacKeptPaint).compactMap { ($0 as? PaintedText)?.box ?? ($0 as? (LiveTextLayer, TextBox))?.1 }.first?.key.text
    }

    func testGeometryRemovingTheFocusedFieldPublishesTheNewFocus() throws {
        let view = try makeView("""
        state bounds = ["width": 0, "height": 0]
        state text = ""
        VStack {
            if bounds.width < 500 { TextField("Compose", text: $text).id("compose") }
            Text("[" + focusedField + "]").id("size")
        }.fillWidth().fillHeight().geometry($bounds)
        """)
        view.focus(try XCTUnwrap(view.element(id: "compose")))
        awaitMain()
        XCTAssertEqual(renderedText(view), "[compose]")

        view.setFrameSize(NSSize(width: 600, height: 400))
        awaitMain()
        XCTAssertNil(view.element(id: "compose"))
        XCTAssertEqual(renderedText(view), "[]")
        XCTAssertFalse(view.hasPendingUpdate)
    }

    func testResizeUsesTheReplacementDocumentsSlotName() throws {
        let body = """
        state oldWidth = 300
        state newWidth = 300
        Text("Width \\(newWidth)").id("size")
        """
        let view = try makeView("meta widthState = \"oldWidth\"\n" + body)
        let replacement = try LoomCompiler.compile("meta widthState = \"newWidth\"\n" + body)
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: replacement)
        let passes = view.runtime.stats.flushes

        view.setFrameSize(NSSize(width: 420, height: 400))

        XCTAssertEqual(view.runtime.value(of: "oldWidth"), .int(300))
        XCTAssertEqual(view.runtime.value(of: "newWidth"), .int(420))
        XCTAssertEqual(renderedText(view), "Width 420")
        awaitMain()
        XCTAssertEqual(view.runtime.stats.flushes, passes + 1)
    }
}
