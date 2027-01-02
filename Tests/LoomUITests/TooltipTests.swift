import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TooltipTests: LoomUITestCase {
    private func makeView(_ source: String, rows: Int = 40) throws -> LoomMacPageView {
        try makeView(document: try Document(data: LoomCompiler.compile(source).encoded()), rows: rows)
    }

    private func makeView(document: Document, rows: Int = 40) throws -> LoomMacPageView {
        let view = openPage(document: document, frame: NSRect(x: 0, y: 0, width: 300, height: 400))
        keepWindow(view, frame: NSRect(x: 0, y: 0, width: 300, height: 400), deferred: true)
        view.runtime.set("rows", .list((1...rows).map { .int($0) }))
        view.updateNow()
        CATransaction.flush()
        return view
    }

    private static var stack: String { get throws { try fixture("tooltip-stack") } }

    private static var list: String { get throws { try fixture("tooltip-list") } }

    private func region(_ view: LoomMacPageView, _ text: String) -> CGRect? {
        (view.tooltips?.regions ?? []).first { $0.text == text }?.rect
    }

    func testDocumentsWithoutTooltipsRegisterNothing() throws {
        let view = try makeView("state rows = []\nVStack { for r in rows key r { Text(\"\\(r)\") } }")
        XCTAssertFalse(view.tooltips != nil)
        XCTAssertTrue((view.tooltips?.regions ?? []).isEmpty)
    }

    func testViewsOfOneDocumentKnowItsTooltips() throws {
        let plain = try LoomCompiler.compile("state rows = []\nVStack { for r in rows key r { Text(\"\\(r)\") } }")
        for _ in 0..<3 {
            let view = openPage(document: plain, frame: NSRect(x: 0, y: 0, width: 300, height: 400))
            XCTAssertFalse(view.tooltips != nil)
        }

        let helped = try LoomCompiler.compile(Self.stack)
        let views = try (0..<2).map { _ in try makeView(document: helped) }
        for view in views {
            XCTAssertTrue(view.tooltips != nil)
            XCTAssertEqual(region(view, "row 3"), CGRect(x: 0, y: 100, width: 300, height: 50))
            XCTAssertEqual((view.tooltips?.regions ?? []).count, 8)
        }
    }

    func testANewOrEditedDocumentFindsItsOwnTooltipNodes() throws {
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let plain = try LoomCompiler.compile("Text(\"plain\")")
        let helped = try LoomCompiler.compile("Text(\"new\").tooltip(\"new help\")")
        let view = try makeView(document: plain)
        XCTAssertFalse(view.tooltips != nil)

        view.update(context: context, document: helped)
        view.updateNow()
        XCTAssertTrue(view.tooltips != nil)
        XCTAssertNotNil(region(view, "new help"))

        view.update(context: context, document: plain)
        view.updateNow()
        XCTAssertFalse(view.tooltips != nil)
        XCTAssertTrue((view.tooltips?.regions ?? []).isEmpty)

        var edited = plain
        XCTAssertFalse(edited.uses(.tooltip))
        edited.nodes = helped.nodes
        edited.root = helped.root
        XCTAssertTrue(edited.uses(.tooltip))
        XCTAssertFalse(plain.uses(.tooltip))
    }

    func testReplacingDocumentRefreshesTooltipRegions() throws {
        let view = try makeView(Self.stack)
        let context = LoomUIContext(theme: .light, localize: { $0 })
        XCTAssertNotNil(region(view, "row 1"))

        view.update(context: context, document: try LoomCompiler.compile("Text(\"plain\")"))
        view.updateNow()
        XCTAssertFalse(view.tooltips != nil)
        XCTAssertTrue((view.tooltips?.regions ?? []).isEmpty)

        view.update(context: context, document: try LoomCompiler.compile("Text(\"new\").tooltip(\"new help\")"))
        view.updateNow()
        XCTAssertTrue(view.tooltips != nil)
        XCTAssertNotNil(region(view, "new help"))
    }

    func testRegionsCoverOnlyTheVisibleRows() throws {
        for source in try [Self.stack, Self.list] {
            let view = try makeView(source)
            XCTAssertTrue(view.tooltips != nil)
            XCTAssertEqual(region(view, "row 3"), CGRect(x: 0, y: 100, width: 300, height: 50))
            XCTAssertNil(region(view, "row 20"))
            XCTAssertTrue((view.tooltips?.regions ?? []).allSatisfy { view.bounds.contains($0.rect) })
            XCTAssertEqual((view.tooltips?.regions ?? []).count, 8)
        }
    }

    func testRegionFollowsAScrolledKeyedChild() throws {
        for source in try [Self.stack, Self.list] {
            let view = try makeView(source)
            let scroll = try XCTUnwrap(view.firstScroll())
            view.scroll(scroll, by: 120)
            CATransaction.flush()
            XCTAssertEqual(region(view, "row 3"), CGRect(x: 0, y: 0, width: 300, height: 30))
            XCTAssertEqual(region(view, "row 4"), CGRect(x: 0, y: 30, width: 300, height: 50))
            XCTAssertNil(region(view, "row 2"))
            XCTAssertNotNil(region(view, "row 10"))
        }
    }

    func testCoveredNativeScrollMovesTooltipRegionsWithoutRenderingRows() throws {
        let view = try makeView(Self.list, rows: 10_000)
        view.renderMargins = (100, 250)
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 120)
        let renders = view.runtime.stats.rowUpdates
        let previous = try XCTUnwrap(region(view, "row 4"))

        view.scroll(scroll, by: 1)

        XCTAssertEqual(view.runtime.stats.rowUpdates, renders)
        XCTAssertEqual(region(view, "row 4"), previous.offsetBy(dx: 0, dy: -1))
    }

    func testRegionsFollowRemovalAndHiding() throws {
        for source in try [Self.stack, Self.list] {
            let view = try makeView(source)
            view.runtime.set("hide", .int(2))
            view.updateNow()
            XCTAssertNil(region(view, "row 2"))
            view.runtime.set("rows", .list([1, 3].map { .int($0) }))
            view.updateNow()
            XCTAssertEqual((view.tooltips?.regions ?? []).map(\.text).sorted(), ["row 1", "row 3"])
            view.runtime.set("rows", .list([]))
            view.updateNow()
            XCTAssertTrue((view.tooltips?.regions ?? []).isEmpty)
        }
    }

    func testSparseTooltipCountFollowsRowLifetimeAndTextChanges() throws {
        let source = try Self.list.replacingOccurrences(of: #".tooltip("row \(r)")"#, with: #".tooltip(r == active ? "active" : "")"#)
        let view = try makeView("state active = 1\n" + source, rows: 1_000)
        let scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertEqual((view.tooltips?.regions ?? []).map(\.text), ["active"])
        view.scroll(scroll, by: 20_000)
        let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        view.runtime.unrealize(list, row: 0)
        XCTAssertTrue((view.tooltips?.regions ?? []).isEmpty)
        view.scroll(scroll, by: -20_000)
        XCTAssertEqual((view.tooltips?.regions ?? []).map(\.text), ["active"])
        view.runtime.set("active", .int(0))
        view.updateNow()
        XCTAssertTrue((view.tooltips?.regions ?? []).isEmpty)
        view.runtime.set("active", .int(2))
        view.updateNow()
        XCTAssertEqual(region(view, "active")?.minY, 50)
        XCTAssertEqual((view.tooltips?.regions ?? []).map(\.text), ["active"])
    }

    func testOwnerAnswersWithTheRegionText() throws {
        let view = try makeView(Self.stack)
        let tag = try XCTUnwrap(view.tooltips!.tags.first)
        let owner = try XCTUnwrap(view.tooltips!.owners[tag])
        XCTAssertEqual(owner.description, "row 1")
        let tags = view.tooltips!.tags
        view.runtime.set("rows", .list((1...40).map { .int($0 == 1 ? 99 : $0) }))
        view.updateNow()
        XCTAssertEqual(view.tooltips!.tags.count, 8)
        XCTAssertTrue((view.tooltips?.regions ?? []).contains { $0.text == "row 99" })
        XCTAssertEqual(view.tooltips!.tags, tags)
        XCTAssertTrue(view.tooltips!.owners[tag] === owner)
        XCTAssertEqual(owner.description, "row 99")
    }

    func testWheelScrollRegistersTooltipsOnceItSettles() throws {
        let view = try makeView(Self.list)
        let scroll = try XCTUnwrap(view.firstScroll())
        let tags = view.tooltips!.tags
        view.scrollWheel(with: wheel(dy: -20), at: CGPoint(x: 100, y: 100))
        XCTAssertEqual(scroll.scrollOffset.y, 20)
        view.runtime.set("hide", .int(3))
        view.updateNow()
        XCTAssertEqual(view.tooltips!.tags, tags)
        awaitMain(after: 0.4)
        XCTAssertEqual(region(view, "row 2")?.minY, 30)
        XCTAssertNil(region(view, "row 3"))
        XCTAssertEqual(region(view, "row 9")?.minY, 330)
        view.runtime.set("hide", .int(2))
        view.updateNow()
        XCTAssertNil(region(view, "row 2"))
        XCTAssertEqual(region(view, "row 3")?.minY, 30)
    }
}
