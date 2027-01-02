import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomTools
@_spi(LoomTools) @testable import LoomUI

final class ViewThatFitsTests: LoomUITestCase {
    private func make(_ source: String, width: CGFloat, height: CGFloat) throws -> LoomMacPageView {
        let view = try openPage(source, width: width, height: height, encoded: true)
        keepWindow(view, deferred: true)
        view.updateNow()
        return view
    }

    private let buttons = """
    state picked = ""
    ViewThatFits {
        HStack(spacing: 0) {
            Button("Wide") { picked = "wide" }.frame(width: 300, height: 40).id("tile")
            Rect().frame(width: 300, height: 40).id("only-wide")
        }
        VStack(spacing: 0) {
            Button("Narrow") { picked = "narrow" }.frame(width: 200, height: 40).id("tile")
        }
    }
    """

    func testUnchosenAlternativesAreNotFoundHitOrListed() throws {
        let view = try make(buttons, width: 400, height: 300)
        XCTAssertNil(view.element(id: "only-wide"))
        let tile = try XCTUnwrap(view.element(id: "tile"))
        XCTAssertEqual(tile.frame.size, CGSize(width: 200, height: 40))
        let found = try XCTUnwrap(view.findTappable("tile"))
        XCTAssertTrue(found === tile)
        XCTAssertTrue(view.elements(where: { $0.style.id == "only-wide" }).isEmpty)
        XCTAssertFalse(view.agentTree(limit: 100).contains { ($0["id"] as? String) == "only-wide" })
        var hit = view.hitQuery("tap", CGPoint(x: 100, y: 20))
        XCTAssertTrue(view.read.elements[try XCTUnwrap(hit?.integer(8))] === tile)
        XCTAssertNil(view.hitQuery("tap", CGPoint(x: 250, y: 20)))
        var unchosen: [Element] = []
        view.tree.forEachDescendant { if $0.style.id == "only-wide" { unchosen.append($0) } }
        XCTAssertEqual(unchosen.count, 1)
        XCTAssertTrue(unchosen[0].isInactiveAlternative)
        XCTAssertFalse(tile.isInactiveAlternative)
    }

    func testSwitchingGroupedAlternativesReleasesTheFieldEditor() throws {
        let view = try make("""
        state draft = "Sample"
        ViewThatFits {
            Group {
                TextField("Message", text: $draft).frame(minWidth: 480).id("editor")
                TextField("Compact", text: $draft).id("editor")
            }
        }
        """, width: 600, height: 100)
        let window = try XCTUnwrap(view.window)
        let wide = try XCTUnwrap(view.element(id: "editor"))
        XCTAssertTrue(view.focusField(id: "editor"))
        XCTAssertEqual(view.focusedFieldId, "editor")
        let editor = try XCTUnwrap(window.firstResponder)

        window.setContentSize(CGSize(width: 350, height: 100))
        view.updateNow()
        XCTAssertFalse(window.firstResponder === editor)
        XCTAssertNil(view.focusedFieldId)
        XCTAssertFalse(view.element(id: "editor") === wide)
        XCTAssertTrue(view.focusField(id: "editor"))

        window.setContentSize(CGSize(width: 600, height: 100))
        view.updateNow()
        XCTAssertNil(view.focusedFieldId)
        XCTAssertTrue(view.element(id: "editor") === wide)
        XCTAssertTrue(view.focusField(id: "editor"))
        XCTAssertEqual(view.runtime.value(of: "draft"), .string("Sample"))
    }

    func testDeveloperLookupSkipsUnchosenAlternatives() throws {
        let dir = try temporaryFolder()
        try buttons.write(to: dir.appendingPathComponent("fits.loom"), atomically: true, encoding: .utf8)
        try """
        test "the narrow alternative is the only one" {
            expect(!element("only-wide").exists)
            expect(element("tile").frame.width == 200)
            tap("tile")
            expect(state("picked") == "narrow")
        }
        """.write(to: dir.appendingPathComponent("fits.test.loom"), atomically: true, encoding: .utf8)
        let report = try LoomDeveloperTools().test(dir.appendingPathComponent("fits.test.loom"))
        XCTAssertEqual(report.failed, 0, report.tests.compactMap(\.error).joined(separator: "\n"))
        XCTAssertEqual(report.passed, 1)
    }

    func testFindTappableSkipsTransparentViews() throws {
        let view = try make("""
        VStack {
            VStack { Button("Continue") { }.id("faded") }.opacity(0)
            Button("Continue") { }.id("shown")
        }
        """, width: 300, height: 200)
        XCTAssertEqual(view.findTappable("Continue")?.style.id, "shown")
        XCTAssertNil(view.findTappable("faded"))
    }
}
