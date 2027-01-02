import AppKit
import XCTest
@testable import LoomUI

final class SectionFolderSwitchTests: LoomUITestCase {
    private final class PointerWindow: NSWindow {
        override var mouseLocationOutsideOfEventStream: NSPoint { CGPoint(x: 200, y: 150) }
    }

    private final class Page: NSView {
        override var isFlipped: Bool { true }
        override func isAccessibilityElement() -> Bool { true }
    }

    private let frame = NSRect(x: 0, y: 0, width: 400, height: 300)

    private func folders(_ count: Int, selected: Int = 0) -> (LoomSections, [NSView]) {
        let sections = LoomSections(frame: frame, count: count, selected: selected)
        let contents = (0..<count).map { _ -> NSView in
            let view = Page(frame: .zero)
            view.wantsLayer = true
            view.autoresizingMask = [.width, .height]
            return view
        }
        for index in max(0, selected - 1)...min(count - 1, selected + 1) { sections.setContent(contents[index], at: index) }
        let window = PointerWindow(contentRect: frame, styleMask: [.borderless], backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        window.contentView = host(sections)
        windows.append(window)
        return (sections, contents)
    }

    private func host(_ sections: LoomSections) -> NSView { sections.view }

    private func shown(_ sections: LoomSections, _ view: NSView) -> NSRect {
        host(sections).convert(view.bounds, from: view)
    }

    private func chain(_ sections: LoomSections, _ view: NSView) -> [NSView] {
        var result: [NSView] = []
        var current: NSView? = view
        while let next = current, next !== host(sections) {
            result.append(next)
            current = next.superview
        }
        return result
    }

    private func spring(_ sections: LoomSections, _ view: NSView) -> CASpringAnimation? {
        chain(sections, view).lazy.compactMap { $0.layer?.animation(forKey: "position") as? CASpringAnimation }.first
    }

    private func alpha(_ sections: LoomSections, _ view: NSView) -> CGFloat {
        chain(sections, view).reduce(1) { $0 * $1.alphaValue }
    }

    private func hit(_ sections: LoomSections, _ point: NSPoint) -> NSView? {
        host(sections).hitTest(point)
    }

    private func accessible(_ sections: LoomSections) -> [NSView] {
        (NSAccessibility.unignoredChildren(from: host(sections).accessibilityChildren() ?? []) as? [NSView]) ?? []
    }

    func testTheSelectedFolderFillsTheSectionAndAloneTakesClicksAndAccessibility() {
        let (sections, contents) = folders(3, selected: 1)
        XCTAssertEqual(shown(sections, contents[1]), frame)
        XCTAssertNotNil(sections.content(at: 0))
        XCTAssertFalse(sections.isAttached(0))
        XCTAssertTrue(hit(sections, NSPoint(x: 20, y: 20)) === contents[1])
        XCTAssertEqual(accessible(sections).map(ObjectIdentifier.init), [ObjectIdentifier(contents[1])])
        XCTAssertNil(contents[0].window)
        XCTAssertTrue(contents[1].window === windows.last)
    }

    func testClickingTheNextTabSlidesBothFoldersAndReportsTheTarget() {
        let (sections, contents) = folders(3)
        var selections: [Int] = []
        var positions: [(CGFloat, Bool)] = []
        sections.onSelect = { selections.append($0) }
        sections.onPosition = { positions.append(($0, $1)) }
        sections.select(1, animated: true)
        XCTAssertEqual(selections, [1])
        XCTAssertEqual(positions.map(\.0), [1])
        XCTAssertEqual(positions.map(\.1), [true])
        XCTAssertEqual(sections.selectedIndex, 1)
        XCTAssertEqual(shown(sections, contents[1]), frame)
        XCTAssertEqual(shown(sections, contents[0]).minX, -400)
        XCTAssertTrue(sections.isAttached(0))
        let incoming = spring(sections, contents[1])
        XCTAssertNotNil(incoming)
        XCTAssertEqual((incoming?.fromValue as? NSValue)?.pointValue.x, 400)
        XCTAssertEqual(incoming?.speed ?? 0, Float(0.5 / LoomSections.settleDuration), accuracy: 0.0001)
        XCTAssertNotNil(spring(sections, contents[0]))
        XCTAssertTrue(hit(sections, NSPoint(x: 20, y: 20)) === contents[1])
        XCTAssertEqual(accessible(sections).map(ObjectIdentifier.init), [ObjectIdentifier(contents[1])])
    }

    func testAKeyboardJumpPastSeveralFoldersOnlyMountsTheEnds() {
        let (sections, contents) = folders(5)
        sections.setContent(contents[4], at: 4)
        var detached: [Int] = []
        sections.onPageDetach = { detached.append($0) }
        sections.select(4, animated: true)
        XCTAssertEqual(sections.selectedIndex, 4)
        XCTAssertTrue(sections.isAttached(0))
        XCTAssertTrue(sections.isAttached(4))
        XCTAssertEqual((1...3).filter { sections.isAttached($0) }, [])
        XCTAssertEqual(shown(sections, contents[4]), frame)
        XCTAssertEqual(shown(sections, contents[0]).minX, -400)
        XCTAssertEqual(spring(sections, contents[4]).flatMap { ($0.fromValue as? NSValue)?.pointValue.x }, 400)
        XCTAssertTrue(detached.isEmpty)
        sections.select(3, animated: false)
        XCTAssertEqual(detached, [0, 4])
        XCTAssertNil(contents[0].window)
        XCTAssertNil(contents[4].window)
        XCTAssertFalse(sections.isAttached(4))
    }

    func testAShortcutWithoutMotionSwitchesAtOnceAndDetachesThePrevious() {
        let (sections, contents) = folders(3)
        var detached: [Int] = []
        sections.onPageDetach = { detached.append($0) }
        sections.select(2, animated: false)
        XCTAssertEqual(detached, [0])
        XCTAssertNil(contents[0].window)
        XCTAssertNil(spring(sections, contents[1]))
        XCTAssertTrue(sections.isAttached(2))
        XCTAssertNil(sections.content(at: 2))
        sections.setContent(contents[2], at: 2)
        XCTAssertEqual(shown(sections, contents[2]), frame)
        XCTAssertTrue(hit(sections, NSPoint(x: 20, y: 20)) === contents[2])
        XCTAssertTrue(contents[2].window === windows.last)
    }

    func testRefreshingANeighbourFolderSwapsItsPageAndKeepsTheSelectedOne() {
        let (sections, contents) = folders(3, selected: 1)
        let fresh = Page(frame: .zero)
        fresh.wantsLayer = true
        sections.setContent(nil, at: 2)
        XCTAssertNil(sections.content(at: 2))
        XCTAssertNil(contents[2].superview)
        sections.setContent(fresh, at: 2)
        XCTAssertTrue(sections.content(at: 2) === fresh)
        XCTAssertEqual(shown(sections, contents[1]), frame)
        XCTAssertTrue(hit(sections, NSPoint(x: 20, y: 20)) === contents[1])
        sections.select(2, animated: false)
        XCTAssertEqual(shown(sections, fresh), frame)
        XCTAssertTrue(hit(sections, NSPoint(x: 20, y: 20)) === fresh)
    }

    func testASwipeParksTheNeighbourThenDragsItInAndOnlyTheSelectedFolderTakesClicks() throws {
        let (sections, contents) = folders(3, selected: 1)
        var positions: [CGFloat] = []
        sections.onPosition = { position, _ in positions.append(position) }
        XCTAssertTrue(try swipe(sections, 1, finger: -30))
        XCTAssertTrue(sections.isAttached(2))
        XCTAssertEqual(alpha(sections, contents[2]), 0)
        XCTAssertEqual(shown(sections, contents[2]), frame)
        XCTAssertTrue(hit(sections, NSPoint(x: 20, y: 20)) === contents[1])
        XCTAssertTrue(try swipe(sections, 2, finger: -60))
        XCTAssertEqual(alpha(sections, contents[2]), 1)
        XCTAssertEqual(shown(sections, contents[1]).minX, -90)
        XCTAssertEqual(shown(sections, contents[2]).minX, 310)
        XCTAssertEqual(positions.last ?? 0, 1.225, accuracy: 0.0001)
        XCTAssertFalse(hit(sections, NSPoint(x: 350, y: 20))?.isDescendant(of: contents[2]) ?? false)
        XCTAssertTrue(hit(sections, NSPoint(x: 20, y: 20)) === contents[1])
        XCTAssertEqual(accessible(sections).map(ObjectIdentifier.init), [ObjectIdentifier(contents[1])])
        XCTAssertTrue(try swipe(sections, 2, finger: -120))
        XCTAssertTrue(try swipe(sections, 4, finger: 0))
        XCTAssertEqual(sections.selectedIndex, 2)
        XCTAssertTrue(hit(sections, NSPoint(x: 350, y: 20)) === contents[2])
    }

    func testAccessibilityHitTestingFollowsSelectionDuringASwipe() throws {
        let (sections, contents) = folders(3, selected: 1)
        let view = sections.view
        let window = try XCTUnwrap(view.window)
        func target(_ x: CGFloat) -> AnyObject? {
            let point = view.convert(NSPoint(x: x, y: 20), to: nil)
            return view.accessibilityHitTest(window.convertPoint(toScreen: point)) as AnyObject?
        }

        XCTAssertTrue(try swipe(sections, 1, finger: -30))
        XCTAssertIdentical(target(350), contents[1])
        XCTAssertTrue(try swipe(sections, 2, finger: -60))
        XCTAssertIdentical(target(20), contents[1])
        XCTAssertIdentical(target(350), view)

        XCTAssertTrue(try swipe(sections, 2, finger: -120))
        XCTAssertTrue(try swipe(sections, 4, finger: 0))
        XCTAssertIdentical(target(350), contents[2])
    }

    func testTheSectionClipsAndResizesItsFolders() {
        let (sections, contents) = folders(2)
        host(sections).layer?.masksToBounds = true
        host(sections).setFrameSize(NSSize(width: 500, height: 320))
        XCTAssertEqual(shown(sections, contents[0]), NSRect(x: 0, y: 0, width: 500, height: 320))
        sections.select(1, animated: false)
        XCTAssertEqual(shown(sections, contents[1]), NSRect(x: 0, y: 0, width: 500, height: 320))
    }
}
