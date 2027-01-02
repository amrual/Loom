import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ScrollTargetsTests: LoomUITestCase {
    static let behaviour = [
        "scrollerInsets(top:bottom:) shortens the knob track of that ScrollView only",
        "a user scroll releases only the hold of the ScrollView it moved",
        "scrolling the second ScrollView keeps the first ScrollView's held row",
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
