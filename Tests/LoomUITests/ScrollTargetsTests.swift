import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ScrollTargetsTests: LoomUITestCase {
    static let behaviour = [
        "scrollElement(id:) finds the vertical ScrollView with that id and answers from a cache until the scroll targets change; an unknown id is nil",
        "scroll(id:toOffset:) moves only the ScrollView with that id; scroll(_:toOffset:) and firstScroll() keep working on the first ScrollView",
        "two ScrollViews of one view scroll independently and keep their own offsets",
        "scrollerInsets(top:bottom:) shortens the knob track of that ScrollView only",
        "a held scroll position is kept per ScrollView: rows merged above one list keep its anchor while the other list keeps its own, and the legacy single hold still anchors the first ScrollView",
        "a user or programmatic scroll releases only the hold of the ScrollView it moved",
    ]

    private func makeView(_ source: String, width: CGFloat = 200, height: CGFloat = 300) throws -> LoomMacPageView {
        let view = try openPage(source, width: width, height: height)
        view.structuralAnimation = 0
        keepWindow(view, frame: NSRect(x: 0, y: 0, width: width, height: height))
        view.updateNow()
        return view
    }

    private func rows(_ range: ClosedRange<Int>) -> Value { .list(range.map { .int($0) }) }

    private func twoScrollView() throws -> LoomMacPageView {
        let view = try makeView(Self.fixture("held-two-scrolls"))
        view.runtime.set("rowsA", rows(1...30))
        view.runtime.set("rowsB", rows(101...130))
        view.updateNow()
        return view
    }

    func testScrollElementFindsScrollsByIdAndFirstScrollStaysTheFirst() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        let b = try XCTUnwrap(view.scrollElement(id: "b"))
        XCTAssertTrue(a !== b)
        XCTAssertTrue(view.firstScroll() === a)
        XCTAssertTrue(view.scrollElement(id: "a") === a)
        XCTAssertNil(view.scrollElement(id: "missing"))
        XCTAssertNil(view.scrollElement(id: "a1"))
    }

    func testScrollElementFindsAScrollViewAfterItsIdChanges() throws {
        let view = try makeView("""
        state tab = "inbox"
        ScrollView { Rect().frame(height: 900) }.frame(width: 100, height: 100).id(tab)
        """)
        XCTAssertNotNil(view.scrollElement(id: "inbox"))
        XCTAssertNil(view.scrollElement(id: "archive"))

        view.runtime.set("tab", .string("archive"))
        view.updateNow()
        XCTAssertNotNil(view.scrollElement(id: "archive"))
        XCTAssertNil(view.scrollElement(id: "inbox"))
    }

    func testScrollerInsetsShortenOnlyTheirKnobTrack() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        let b = try XCTUnwrap(view.scrollElement(id: "b"))
        var top: CGFloat = 0, bottom: CGFloat = 0
        func gaps(_ e: Element) -> [CGFloat] {
            let insets = e.styleScrollerInsets
            return [0, e.contentSize.height - e.frame.height].map { offset in
                var knobs = view.session.handle?.observe([.string("barKnobs"), .double(e.frame.width), .double(e.frame.height), .double(e.contentSize.height), .double(offset), .double(view.text.scale), .double(Double(insets?.top ?? top)), .double(Double(insets?.bottom ?? bottom)), .double(e.contentInsetTop), .double(e.contentInsetBottom)])
                guard let rect = knobs?.rect() else { return .nan }
                return offset == 0 ? rect.minY : e.frame.height - rect.maxY
            }
        }
        XCTAssertEqual(gaps(a), [50, 10])
        XCTAssertEqual(gaps(b)[0], 0)
        (top, bottom) = (7, 3)
        XCTAssertEqual(gaps(a), [50, 10])
        XCTAssertEqual(gaps(b), [7, 3])
        view.runtime.set("inset", .int(80))
        view.updateNow()
        XCTAssertEqual(gaps(a)[0], 80)
    }

    func testAJumpRemainsCenteredWhenEarlierRowsAreMeasured() throws {
        let view = try makeView(Self.fixture("held-overestimated"), height: 500)
        let scroll = try XCTUnwrap(view.firstScroll()), landed = expectation(description: "landing")
        view.jumpRows(in: scroll.style.id, to: 0, position: .init(key: .int(20), offset: 110), duration: 0.25) { completed in
            XCTAssertTrue(completed)
            landed.fulfill()
        }
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        view.needsLayout = true
        view.updateNow()
        wait(for: [landed], timeout: 1)
        XCTAssertEqual(try XCTUnwrap(view.renderedRows().first { $0.key == .int(20) }).rect.minY, 110, accuracy: 0.5)
    }

    func testHeldPositionsAreKeptPerScrollView() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        let b = try XCTUnwrap(view.scrollElement(id: "b"))
        let anchorA = try XCTUnwrap(view.rowPosition(in: a.style.id))
        let anchorB = try XCTUnwrap(view.rowPosition(in: b.style.id))
        XCTAssertEqual(view.scrollPosition(id: "b"), anchorB)
        XCTAssertNotEqual(anchorA.key, anchorB.key)
        view.setScrollPosition(anchorA, inScrollWithID: a.style.id, updateImmediately: false)
        view.setScrollPosition(anchorB, inScrollWithID: "b", updateImmediately: false)
        view.runtime.set("rowsA", rows(-9...30))
        view.runtime.set("rowsB", rows(91...130))
        view.updateNow()
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "a1"))).minY, 50, accuracy: 0.5)
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "b101"))).minY, 0, accuracy: 0.5)
        XCTAssertEqual(a.scrollOffset.y, 10 * 40, accuracy: 0.5)
        XCTAssertEqual(b.scrollOffset.y, 10 * 40, accuracy: 0.5)
    }

    func testAProgrammaticScrollReleasesOnlyTheHoldOfItsScrollView() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        let b = try XCTUnwrap(view.scrollElement(id: "b"))
        view.setScrollPosition(try XCTUnwrap(view.rowPosition(in: a.style.id)), inScrollWithID: a.style.id, updateImmediately: false)
        view.setScrollPosition(try XCTUnwrap(view.rowPosition(in: b.style.id)), inScrollWithID: b.style.id, updateImmediately: false)
        view.scroll(a, toOffset: 0, animated: false)
        view.runtime.set("rowsA", rows(-9...30))
        view.runtime.set("rowsB", rows(91...130))
        view.updateNow()
        XCTAssertEqual(a.scrollOffset.y, 0, accuracy: 0.5)
        XCTAssertEqual(b.scrollOffset.y, 10 * 40, accuracy: 0.5)
    }

    func testAUserScrollReleasesOnlyTheHoldOfItsScrollView() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        let b = try XCTUnwrap(view.scrollElement(id: "b"))
        view.setScrollPosition(try XCTUnwrap(view.rowPosition(in: a.style.id)), inScrollWithID: a.style.id, updateImmediately: false)
        view.setScrollPosition(try XCTUnwrap(view.rowPosition(in: b.style.id)), inScrollWithID: b.style.id, updateImmediately: false)
        let point = CGPoint(x: a.frame.midX, y: a.frame.midY)
        view.scrollWheel(with: try gesture(0, phase: 1), at: point)
        view.scrollWheel(with: try gesture(-5), at: point)
        view.scrollWheel(with: try gesture(5), at: point)
        view.runtime.set("rowsA", rows(-9...30))
        view.runtime.set("rowsB", rows(91...130))
        view.updateNow()
        XCTAssertEqual(a.scrollOffset.y, 0, accuracy: 0.5)
        XCTAssertEqual(b.scrollOffset.y, 10 * 40, accuracy: 0.5)
        view.setScrollPosition(nil, inScrollWithID: b.style.id)
        view.scroll(b, toOffset: 0, animated: false)
        view.runtime.set("rowsB", rows(81...130))
        view.updateNow()
        XCTAssertEqual(b.scrollOffset.y, 0, accuracy: 0.5)
    }

    func testScrollingAnotherScrollViewKeepsTheLegacyHold() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        let b = try XCTUnwrap(view.scrollElement(id: "b"))
        view.setScrollPosition(try XCTUnwrap(view.scrollPosition()), updateImmediately: false)
        view.scrollWheel(with: try gesture(-5, phase: 1), at: CGPoint(x: b.frame.midX, y: b.frame.midY))
        view.runtime.set("rowsA", rows(-9...30))
        view.updateNow()
        XCTAssertEqual(a.scrollOffset.y, 10 * 40, accuracy: 0.5)
    }

    func testScrollElementSkipsUnchosenFitsAlternativesAndRemembersMisses() throws {
        let view = try makeView(Self.fixture("scroll-target-choices"))
        XCTAssertNil(view.scrollElement(id: "nothing"))
        XCTAssertNil(view.scrollElement(id: "nothing"))
        XCTAssertNotNil(view.scrollElement(id: "wideScroll"))
        XCTAssertNil(view.scrollElement(id: "narrowScroll"))
    }

    func testScrollTargetsFollowTheShownFitsAlternative() throws {
        let view = try makeView(Self.fixture("scroll-target-width"), width: 400)
        XCTAssertNil(view.scrollElement(id: "wide"))
        XCTAssertTrue(view.firstScroll() === view.scrollElement(id: "narrow"))

        view.setFrameSize(NSSize(width: 600, height: 300))
        view.updateNow()
        let wide = try XCTUnwrap(view.scrollElement(id: "wide"))
        XCTAssertNil(view.scrollElement(id: "narrow"))
        XCTAssertTrue(view.firstScroll() === wide)
    }

    func testTheLegacyHoldStillAnchorsTheFirstScrollView() throws {
        let view = try twoScrollView()
        let a = try XCTUnwrap(view.scrollElement(id: "a"))
        let anchor = try XCTUnwrap(view.scrollPosition())
        XCTAssertEqual(anchor, view.rowPosition(in: a.style.id))
        view.setScrollPosition(anchor, updateImmediately: false)
        view.runtime.set("rowsA", rows(-9...30))
        view.updateNow()
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "a1"))).minY, 50, accuracy: 0.5)
        XCTAssertEqual(a.scrollOffset.y, 10 * 40, accuracy: 0.5)
    }

    func testAFocusedButtonIsRevealedBetweenTheContentInsets() throws {
        let view = try makeView("""
        ScrollView {
            VStack(spacing: 0) { for r in range(20) key r { Button("Row \\(r)") {}.frame(height: 40).fillWidth().id("b\\(r)") } }
        }.fillWidth().fillHeight().contentInsets(top: 60, bottom: 50).id("s")
        """)
        let scroll = try XCTUnwrap(view.scrollElement(id: "s"))
        view.focus(try XCTUnwrap(view.element(id: "b5")))
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "b5"))).maxY, 300 - 50 - 8)
        view.scroll(scroll, toOffset: 300, animated: false)
        view.focus(try XCTUnwrap(view.element(id: "b6")))
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "b6"))).minY, 60 + 8)
        view.scroll(scroll, toOffset: 0, animated: false)
        _ = view.reveal(id: "b5")
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "b5"))).maxY, 300 - 50)
        view.scroll(scroll, toOffset: 300, animated: false)
        _ = view.reveal(id: "b6")
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "b6"))).minY, 60)
    }
}
