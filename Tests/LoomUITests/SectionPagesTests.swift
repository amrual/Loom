import AppKit
import XCTest
@testable import LoomUI

final class SectionPagesTests: XCTestCase {
    private let frame = NSRect(x: 0, y: 0, width: 400, height: 300)

    private func content() -> NSView {
        let view = NSView(frame: NSRect(x: 0, y: 0, width: 10, height: 10))
        view.wantsLayer = true
        return view
    }

    func testTransparentPagesKeepTheBackdropAcrossSelectionAndThemeChanges() throws {
        let sections = LoomSections(frame: frame, count: 2)
        sections.setContent(content(), at: 0)
        sections.setContent(content(), at: 1)
        let view = try XCTUnwrap(sections.view as? LoomMacPageView)
        XCTAssertEqual(view.renderer.root.backgroundColor?.alpha ?? 0, 0)
        view.replaceTheme(.dark)
        sections.select(1, animated: false)
        XCTAssertEqual(view.renderer.root.backgroundColor?.alpha ?? 0, 0)
    }

    func testHostedPagesPlaceTheirContentAndOnlyTheSelectedOneTakesInput() throws {
        let sections = LoomSections(frame: frame, count: 3, selected: 1)
        let selected = content()
        let neighbor = content()
        sections.setContent(selected, at: 1)
        sections.setContent(neighbor, at: 0)
        XCTAssertTrue(sections.content(at: 1) === selected)
        XCTAssertTrue(sections.content(at: 0) === neighbor)
        XCTAssertNil(sections.content(at: 2))
        XCTAssertNil(sections.content(at: 3))
        XCTAssertEqual(selected.frame, NSRect(origin: .zero, size: frame.size))
        XCTAssertTrue(selected.superview === sections.view)
        XCTAssertNil(neighbor.superview)
        XCTAssertTrue(sections.view.subviews.allSatisfy { $0 === selected })
        let point = NSPoint(x: 20, y: 20)
        XCTAssertTrue(sections.view.hitTest(point) === selected)
        sections.setContent(nil, at: 0)
        XCTAssertNil(sections.content(at: 0))
        XCTAssertNil(neighbor.superview)
        sections.setContent(nil, at: 1)
        XCTAssertNil(selected.superview)
        XCTAssertTrue(sections.view.hitTest(point) === sections.view)
    }

    func testSettlingAwayDetachesThePageAndReportsIt() throws {
        let sections = LoomSections(frame: frame, count: 2, selected: 0)
        let first = content()
        sections.setContent(first, at: 0)
        var detached: [Int] = []
        sections.onPageDetach = { detached.append($0) }
        XCTAssertTrue(sections.isAttached(0))
        XCTAssertFalse(sections.isAttached(1))
        sections.select(1, animated: false)
        XCTAssertEqual(sections.selectedIndex, 1)
        XCTAssertTrue(sections.isAttached(1))
        XCTAssertFalse(sections.isAttached(0))
        XCTAssertEqual(detached, [0])
        XCTAssertNil(first.superview)
        XCTAssertNotNil(sections.content(at: 0))
    }

    func testANeighbourMountsBelowTheSelectedPageAndASwappedPageKeepsItsPlace() throws {
        let sections = LoomSections(frame: frame, count: 3, selected: 1)
        let pages = (0..<3).map { _ in content() }
        for (index, page) in pages.enumerated() { sections.setContent(page, at: index) }
        sections.select(2, animated: true)
        XCTAssertEqual(sections.view.subviews.map(ObjectIdentifier.init), [pages[2], pages[1]].map(ObjectIdentifier.init))
        let fresh = content()
        sections.setContent(fresh, at: 2)
        XCTAssertEqual(sections.view.subviews.map(ObjectIdentifier.init), [fresh, pages[1]].map(ObjectIdentifier.init))
        XCTAssertEqual(fresh.frame, NSRect(origin: .zero, size: frame.size))
        XCTAssertNotNil(fresh.layer?.animation(forKey: "position"))
        XCTAssertNil(pages[2].superview)
    }

    func testTheSectionsAreFoundByTheirViewAndFollowItsSize() {
        let sections = LoomSections(frame: frame, count: 2)
        let page = content()
        page.autoresizingMask = [.width, .height]
        sections.setContent(page, at: 0)
        XCTAssertTrue(LoomSections.hosting(sections.view) === sections)
        XCTAssertNil(LoomSections.hosting(page))
        sections.view.setFrameSize(NSSize(width: 520, height: 280))
        XCTAssertEqual(page.frame, NSRect(x: 0, y: 0, width: 520, height: 280))
    }
}
