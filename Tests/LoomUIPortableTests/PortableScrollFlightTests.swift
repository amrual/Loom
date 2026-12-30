#if LOOM_PORTABLE
import Foundation
import LoomCompiler
import LoomCore
@testable import LoomNavigation
@testable import LoomUI
import XCTest

final class PortableScrollFlightTests: HeldMotionTestCase {
    private let height: CGFloat = 200
    private var answers: [Bool] = []

    override func setUp() {
        super.setUp()
        let still = LoomPortableInput.shared.reducesMotion
        answers = []
        addTeardownBlock { LoomPortableInput.shared.reducesMotion = still }
    }

    private func open(_ count: Int = 5000, at offset: CGFloat = 0, row: String = "Rect().fillWidth().frame(height: 20)", scroller: String = "ScrollView") throws -> (view: LoomView, list: Element) {
        let source = """
        state rows = []
        state tall = -1
        \(scroller) { List(spacing: 0) { for row in rows key row { \(row).id("row" + str(row)) } } }.fillWidth().fillHeight().id("list")
        """
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), initialState: ["rows": numbers(Array(0..<count))],
                            frame: CGRect(x: 0, y: 0, width: 100, height: height), trust: .app)
        let list = try XCTUnwrap(view.firstScroll())
        view.scroll(list, toOffset: offset, animated: false)
        view.updateNow()
        return (view, list)
    }

    private func frame(_ view: LoomView, after interval: Double = 0) {
        now += interval
        view.advanceScrolling()
        view.updateIfPending()
    }

    private func fly(_ page: (view: LoomView, list: Element), to offset: CGFloat, duration: Double = 1) {
        page.view.scroll(page.list, toOffset: offset, animated: true, duration: duration, timing: .named("linear")) { self.answers.append($0) }
    }

    private func place(_ id: String, in page: (view: LoomView, list: Element)) -> CGFloat? {
        page.view.element(id: id).map { page.view.rect(of: $0).minY - page.view.rect(of: page.list).minY }
    }

    private func built(_ view: LoomView) -> Set<Int> {
        let rows = view.runtime.lazyForEaches[0].lazyRows ?? []
        return Set(rows.indices.filter { rows[$0] != nil })
    }

    func testAFarScrollStartsOneViewportAwayAndBuildsOnlyWhatItShows() throws {
        for (from, to) in [(CGFloat(90_000), CGFloat(0)), (0, 90_000), (0, 99_800)] {
            let page = try open(at: from)
            answers = []
            var rows: Set<Int> = [], before = built(page.view), offsets: [CGFloat] = []
            page.view.scroll(page.list, toOffset: to, animated: true) { self.answers.append($0) }
            for _ in 0..<24 {
                frame(page.view, after: 1.0 / 60)
                let now = built(page.view)
                rows.formUnion(now.subtracting(before))
                before = now
                offsets.append(page.list.scrollOffset.y)
            }
            XCTAssertLessThanOrEqual(offsets.map { abs($0 - to) }.max() ?? 0, height, "\(from) \(to)")
            XCTAssertEqual(offsets, from < to ? offsets.sorted() : offsets.sorted(by: >), "\(from) \(to)")
            XCTAssertGreaterThan(Set(offsets).count, 5, "\(from) \(to)")
            XCTAssertLessThan(rows.count, 80, "\(from) \(to)")
            XCTAssertEqual(page.list.scrollOffset.y, to)
            XCTAssertEqual(answers, [true])
            XCTAssertNil(page.view.scrollFlight(of: page.list))
        }
    }

    func testANearScrollCoversItsWholeWay() throws {
        let page = try open(at: 100)
        fly(page, to: 300)
        frame(page.view)
        XCTAssertEqual(page.list.scrollOffset.y, 100)
        frame(page.view, after: 0.25)
        XCTAssertEqual(page.list.scrollOffset.y, 150, accuracy: 0.5)
        frame(page.view, after: 0.75)
        XCTAssertEqual(page.list.scrollOffset.y, 300)
        XCTAssertEqual(answers, [true])
    }

    func testRowsThatArriveOrLeaveAboveCarryTheFlight() throws {
        for (rows, shift) in [([5000, 5001, 5002] + Array(0..<5000), CGFloat(60)), (Array(3..<5000), -60)] {
            let page = try open(at: 1000)
            answers = []
            fly(page, to: 1200)
            frame(page.view, after: 0.5)
            XCTAssertEqual(page.list.scrollOffset.y, 1100, accuracy: 0.5)
            let shown = try XCTUnwrap(place("row56", in: page))
            page.view.runtime.set("rows", numbers(rows))
            page.view.updateNow()
            XCTAssertEqual(try XCTUnwrap(place("row56", in: page)), shown, accuracy: 0.5)
            XCTAssertEqual(try XCTUnwrap(page.view.scrollFlight(of: page.list)).remaining, 0.5, accuracy: 0.001)
            XCTAssertEqual(answers, [])
            frame(page.view, after: 0.25)
            XCTAssertEqual(page.list.scrollOffset.y, 1150 + shift, accuracy: 0.5)
            frame(page.view, after: 0.25)
            XCTAssertEqual(page.list.scrollOffset.y, 1200 + shift, accuracy: 0.5)
            XCTAssertEqual(try XCTUnwrap(place("row60", in: page)), 0, accuracy: 0.5)
            XCTAssertEqual(answers, [false])
        }
    }

    func testRowsMeasuredOnTheWayDoNotEndTheFlight() throws {
        let page = try open(2000, at: 30_000, row: "Rect().fillWidth().frame(height: 20 + row % 7 * 9)")
        page.view.scroll(page.list, toOffset: 0, animated: true) { self.answers.append($0) }
        var offsets: [CGFloat] = []
        for _ in 0..<24 {
            frame(page.view, after: 1.0 / 60)
            offsets.append(page.list.scrollOffset.y)
        }
        XCTAssertEqual(offsets, offsets.sorted(by: >))
        XCTAssertGreaterThan(Set(offsets).count, 5)
        XCTAssertEqual(page.list.scrollOffset.y, 0)
        XCTAssertEqual(answers, [true])
    }

    func testAFlightToTheEndFollowsTheEnd() throws {
        for scroller in ["ScrollView", "ScrollView(anchor: .bottom)"] {
            let page = try open(at: 0, scroller: scroller)
            answers = []
            XCTAssertEqual(page.list.anchorsBottom, scroller.contains("bottom"))
            fly(page, to: page.list.maxScrollOffset)
            frame(page.view, after: 0.5)
            page.view.runtime.set("rows", numbers(Array(0..<5005)))
            page.view.updateNow()
            frame(page.view)
            let shown = page.list.scrollOffset.y
            XCTAssertLessThan(shown, page.list.maxScrollOffset - 100, scroller)
            frame(page.view, after: 0.25)
            XCTAssertGreaterThan(page.list.scrollOffset.y, shown, scroller)
            frame(page.view, after: 0.25)
            XCTAssertEqual(page.list.maxScrollOffset, 99_900, scroller)
            XCTAssertEqual(page.list.scrollOffset.y, 99_900, scroller)
            XCTAssertEqual(page.list.sticksToBottom, page.list.anchorsBottom, scroller)
            XCTAssertEqual(answers, [false], scroller)
        }
    }

    func testContentShorterThanTheViewportEndsTheFlightAtItsTop() throws {
        let page = try open(at: 0)
        fly(page, to: 5000)
        frame(page.view, after: 0.5)
        page.view.runtime.set("rows", numbers([1, 2, 3]))
        page.view.updateNow()
        XCTAssertEqual(page.list.scrollOffset.y, 0)
        frame(page.view, after: 0.6)
        XCTAssertEqual(page.list.scrollOffset.y, 0)
        XCTAssertEqual(answers, [false])
        fly(page, to: 5000)
        XCTAssertEqual(answers, [false, true])
        XCTAssertNil(page.view.scrollFlight(of: page.list))
    }

    func testAListThatShrinksUnderAFlightNeverJumpsBack() throws {
        for (target, left, end) in [(CGFloat(5000), 240, CGFloat(4600)), (99_800, 4985, 99_500)] {
            let page = try open(at: 0)
            answers = []
            fly(page, to: target)
            frame(page.view, after: 0.5)
            page.view.runtime.set("rows", numbers(Array(0..<left)))
            page.view.updateNow()
            XCTAssertEqual(page.list.scrollOffset.y, end)
            for _ in 0..<6 {
                frame(page.view, after: 0.1)
                XCTAssertEqual(page.list.scrollOffset.y, end, accuracy: 0.01)
            }
            XCTAssertEqual(answers, [false])
        }
    }

    func testAScrollInsideAPresentationUpdateDoesNotLayOut() throws {
        let page = try open(at: 1000)
        let laidOut = page.view.surface.session.lastUpdate
        page.view.performPresentationUpdate { fly(page, to: 0) }
        XCTAssertEqual(page.view.surface.session.lastUpdate, laidOut)
        frame(page.view, after: 1)
        XCTAssertEqual(page.list.scrollOffset.y, 0)
    }

    func testTheUserStopsAFarFlightWhereItIsShown() throws {
        for stop in [{ view, list in view.scrollByUser(list, by: 0) }, { _, list in list.scrollOffset.y -= 7 }] as [(LoomView, Element) -> Void] {
            let page = try open(at: 90_000)
            answers = []
            fly(page, to: 0)
            frame(page.view, after: 0.5)
            XCTAssertEqual(page.list.scrollOffset.y, 100, accuracy: 0.5)
            stop(page.view, page.list)
            let stopped = page.list.scrollOffset.y
            for _ in 0..<4 { frame(page.view, after: 0.3) }
            XCTAssertEqual(page.list.scrollOffset.y, stopped)
            XCTAssertEqual(answers, [false])
        }
    }

    func testASecondScrollStartsFromTheShownOffsetAndEachAnswersOnce() throws {
        let page = try open(at: 1000)
        fly(page, to: 1200)
        frame(page.view, after: 0.5)
        page.view.scroll(page.list, toOffset: 1000, animated: true, duration: 1, timing: .named("linear")) { self.answers.append($0) }
        XCTAssertEqual(answers, [false])
        XCTAssertEqual(page.list.scrollOffset.y, 1100, accuracy: 0.5)
        frame(page.view, after: 0.5)
        XCTAssertEqual(page.list.scrollOffset.y, 1050, accuracy: 0.5)
        frame(page.view, after: 0.6)
        frame(page.view, after: 0.6)
        XCTAssertEqual(page.list.scrollOffset.y, 1000)
        XCTAssertEqual(answers, [false, true])
    }

    func testRemovingTheRequestedRowEndsItsJump() throws {
        let page = try open(100)
        page.view.scroll(page.list, toOffset: 0, position: .init(key: .int(60), offset: 20), animated: true, duration: 1, timing: .named("linear")) { self.answers.append($0) }
        XCTAssertEqual(page.view.restingScrollOffset(of: page.list), 1180)
        frame(page.view, after: 0.25)
        XCTAssertTrue(answers.isEmpty)
        page.view.runtime.set("rows", numbers(Array(0..<100).filter { $0 != 60 }))
        page.view.updateNow()
        XCTAssertNil(page.view.scrollFlight(of: page.list))
        XCTAssertEqual(answers, [false])
        frame(page.view, after: 2)
        XCTAssertEqual(answers, [false])
    }

    private func checkUserScroll(_ view: LoomView, _ list: Element, line: UInt = #line) {
        XCTAssertTrue(view.runtime.ownsScroll(list), line: line)
        let before = list.scrollPosition
        view.scrollByUser(list, by: 27)
        XCTAssertEqual(list.scrollPosition, before + 27, line: line)
    }

    func testAHostedChildCanStillScrollItsList() throws {
        let parent = try open(100), child = try open(200)
        parent.view.addSubview(child.view)
        child.view.updateNow()
        checkUserScroll(child.view, child.list)
        XCTAssertEqual(parent.list.scrollPosition, 0)
    }

    func testAPinnedRowsListStillAcceptsUserScroll() throws {
        let source = try open(200)
        let overlay = try LoomCompiler.compile("""
        ZStack { ScrollView { Rect().frame(height: 4000) }.frame(width: 100, height: 80).rowPin(id: "pin", from: 0, to: 10, line: 0).id("inner") }
        """)
        let pins = LoomView(document: overlay, context: LoomUIContext(theme: .light, localize: { $0 }), initialState: [:], frame: source.view.bounds, trust: .app)
        source.view.addSubview(pins)
        pins.pinRows(to: source.view)
        pins.updateNow()
        checkUserScroll(pins, try XCTUnwrap(pins.scrollElement(id: "inner")))
        checkUserScroll(source.view, source.list)
    }

    func testReloadingTheSameDocumentKeepsTheListScrollable() throws {
        let (view, list) = try open(200)
        view.reload(context: LoomUIContext(theme: .light, localize: { $0 }), document: view.runtime.document)
        view.updateNow()
        XCTAssertTrue(view.firstScroll() === list)
        checkUserScroll(view, list)
    }

    func testInputForARetiredListCannotCancelTheNextPagesJump() throws {
        let (view, retired) = try open(200)
        let next = try LoomCompiler.compile("ScrollView { Rect().frame(height: 4000) }.fillWidth().fillHeight()")
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: next)
        view.updateNow()
        let current = try XCTUnwrap(view.firstScroll())
        XCTAssertFalse(current === retired)
        XCTAssertFalse(view.runtime.ownsScroll(retired))
        XCTAssertEqual(current.scrollInstance, retired.scrollInstance)
        fly((view, current), to: 200)
        frame(view, after: 0.5)
        XCTAssertEqual(current.scrollPosition, 100, accuracy: 0.01)
        view.scrollByUser(retired, by: -7)
        XCTAssertTrue(answers.isEmpty)
        frame(view, after: 0.5)
        XCTAssertEqual(current.scrollPosition, 200, accuracy: 0.01)
        XCTAssertEqual(answers, [true])
    }

    func testReplacingThePageInAReplyKeepsEachBinderOnItsOwnDocument() throws {
        let (view, list) = try open(200)
        let middle = try LoomCompiler.compile("Spacer()"), last = try LoomCompiler.compile(#"ScrollView { Rect().frame(height: 3000) }.fillWidth().fillHeight().id("third")"#)
        var bound: [Document] = []
        view.scroll(list, toOffset: 200, animated: true, duration: 1) { landed in
            self.answers.append(landed)
            XCTAssertEqual(bound, [middle])
            XCTAssertTrue(view.theme.isDark)
            view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: last) { current in
                XCTAssertEqual(current.runtime.document, last)
                bound.append(current.runtime.document)
            }
        }
        view.update(context: LoomUIContext(theme: .dark, localize: { $0 }), document: middle) { current in
            XCTAssertEqual(current.runtime.document, middle)
            bound.append(current.runtime.document)
        }
        frame(view, after: 2)
        XCTAssertEqual(bound, [middle, last])
        XCTAssertEqual(view.runtime.document, last)
        XCTAssertEqual(try XCTUnwrap(view.scrollElement(id: "third")).maxScrollOffset, 2800)
        XCTAssertFalse(view.theme.isDark)
        XCTAssertEqual(answers, [false])
    }

    func testAClosingReplyMovesOnlyTheReplacementList() throws {
        let (view, old) = try open(200)
        let next = try LoomCompiler.compile("ScrollView { Rect().frame(height: 4000) }.fillWidth().fillHeight()")
        view.scroll(old, toOffset: 200, animated: true, duration: 1, timing: .named("linear")) { landed in
            self.answers.append(landed)
            guard let list = view.firstScroll() else { return XCTFail("Missing replacement list") }
            self.fly((view, list), to: 150)
        }
        frame(view, after: 0.5)
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: next)
        XCTAssertEqual(answers, [false])
        frame(view, after: 1)
        XCTAssertEqual(try XCTUnwrap(view.firstScroll()).scrollPosition, 150)
        XCTAssertEqual(old.scrollPosition, 100, accuracy: 0.01)
        XCTAssertEqual(answers, [false, true])
    }

    func testClosingAPageDuringAJumpLeavesNoLateCallback() throws {
        let page = try open(at: 1000), later = LoomHostMotion.later
        var alarms: [() -> Void] = []
        LoomHostMotion.later = { alarms.append($1) }
        defer { LoomHostMotion.later = later }
        fly(page, to: 1200)
        frame(page.view, after: 0.5)
        XCTAssertEqual(page.list.scrollPosition, 1100, accuracy: 0.01)
        XCTAssertEqual(alarms.count, 1)
        page.view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile("Text(\"closed\")"))
        XCTAssertEqual(answers, [false])
        now += 1
        for alarm in alarms { alarm() }
        frame(page.view)
        XCTAssertEqual(page.list.scrollPosition, 1100, accuracy: 0.01)
        XCTAssertEqual(answers, [false])
        XCTAssertNil(page.view.scrollFlight(of: page.list))
    }

    func testReducedMotionJumps() throws {
        let page = try open(at: 1000)
        LoomPortableInput.shared.reducesMotion = true
        fly(page, to: 50)
        XCTAssertEqual(page.list.scrollOffset.y, 50)
        XCTAssertEqual(answers, [true])
    }

    func testAFlightNobodyDrawsStillAnswers() throws {
        let page = try open(at: 1000), later = LoomHostMotion.later
        var alarms: [(delay: Double, ring: () -> Void)] = []
        LoomHostMotion.later = { alarms.append(($0, $1)) }
        defer { LoomHostMotion.later = later }
        fly(page, to: 0)
        XCTAssertEqual(alarms.count, 1)
        now += 0.4
        alarms.removeFirst().ring()
        XCTAssertEqual(answers, [])
        XCTAssertEqual(try XCTUnwrap(alarms.first).delay, 0.65, accuracy: 0.001)
        now += try XCTUnwrap(alarms.first).delay
        alarms.removeFirst().ring()
        XCTAssertEqual(page.list.scrollOffset.y, 0)
        XCTAssertEqual(answers, [true])
        XCTAssertTrue(alarms.isEmpty)
    }
}
#endif
