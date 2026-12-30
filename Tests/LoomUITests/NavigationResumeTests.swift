import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class NavigationResumeTests: XCTestCase {
    private func make(trust: LoomTrust = .untrusted) throws -> (LoomView, NSWindow, Element) {
        let view = try loomView(#"""
        state ids = range(0, 400)
        state tick = 0
        ZStack(alignment: .topLeading) {
            ScrollView {
                List(spacing: 0) {
                    for i in ids key i {
                        Rect().fill(i % 2 == 0 ? "#3366cc" : "#66cc33").frame(height: 40).fillWidth().id("row_\(i)")
                    }
                }.fillWidth()
            }.fillWidth().fillHeight().id("feed")
            Text("tick \(tick)").id("tick")
        }.fillWidth().fillHeight()
        """#, width: 300, height: 400, trust: trust, encoded: true)
        let window = makeWindow(view, style: [.titled])
        view.updateNow()
        let scroll = try XCTUnwrap(view.firstScroll())
        return (view, window, scroll)
    }

    private func pump(_ seconds: Double) {
        let deadline = Date().addingTimeInterval(seconds)
        while Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.004))
        }
    }

    private func update(_ view: LoomView, _ tick: Int) {
        view.runtime.set("tick", .int(tick))
        view.updateNow()
    }

    private func replaceDuringJump(replaceAgain: Bool) throws {
        let (view, window, scroll) = try make(trust: .app)
        defer { window.close() }
        var alarms: [() -> Void] = [], answers: [Bool] = []
        let context = LoomUIContext(theme: .dark, localize: { $0 })
        var bound: [Document] = []
        let next = try LoomCompiler.compile("ScrollView { Rect().frame(height: 4000) }.fillWidth().fillHeight()")
        let last = try LoomCompiler.compile(#"ScrollView { Rect().frame(height: 3000) }.fillWidth().fillHeight().id("third")"#)
        view.scheduleScrollCompletion = { alarms.append($1) }
        view.scroll(scroll, toOffset: 200, animated: true, duration: 1) { landed in
            answers.append(landed)
            XCTAssertEqual(view.runtime.document, next)
            XCTAssertEqual(bound, [next])
            XCTAssertTrue(view.theme.isDark)
            if replaceAgain {
                view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: last) { current in
                    XCTAssertEqual(current.runtime.document, last)
                    bound.append(current.runtime.document)
                }
            } else {
                view.updateNow()
                guard let list = view.firstScroll() else { return XCTFail("Missing replacement list") }
                view.scroll(list, toOffset: 150, animated: true, duration: 1) { answers.append($0) }
            }
        }
        XCTAssertTrue(answers.isEmpty)
        let old = alarms, oldOffset = scroll.scrollPosition
        XCTAssertFalse(old.isEmpty)
        view.update(context: context, document: next) { current in
            XCTAssertEqual(current.runtime.document, next)
            bound.append(current.runtime.document)
        }
        XCTAssertEqual(answers, [false])
        for alarm in old { alarm() }
        XCTAssertEqual(answers, [false])
        XCTAssertEqual(view.runtime.document, replaceAgain ? last : next)
        XCTAssertEqual(bound, replaceAgain ? [next, last] : [next])
        XCTAssertEqual(view.theme.isDark, !replaceAgain)
        for alarm in alarms { alarm() }
        XCTAssertEqual(answers, replaceAgain ? [false] : [false, true])
        view.updateNow()
        if replaceAgain {
            XCTAssertGreaterThan(try XCTUnwrap(view.scrollElement(id: "third")).maxScrollOffset, 0)
        } else {
            XCTAssertEqual(try XCTUnwrap(view.firstScroll()).scrollPosition, 150)
            XCTAssertEqual(scroll.scrollPosition, oldOffset)
        }
    }

    func testAClosingReplyCanStartAnotherJump() throws { try replaceDuringJump(replaceAgain: false) }
    func testAClosingReplyCanReplaceTheDocumentAgain() throws { try replaceDuringJump(replaceAgain: true) }

    func testAConditionalScrollAcceptsAJumpBeforeSwiftLayout() throws {
        let view = try loomView("""
        state shown = false
        ZStack { if shown { ScrollView { Rect().frame(height: 4000) }.fillWidth().fillHeight().id("feed") } }
        """, width: 200, height: 120, trust: .app, encoded: true)
        let window = makeWindow(view)
        defer { window.close() }
        window.orderFrontRegardless()
        view.updateNow()
        XCTAssertNil(view.scrollElement(id: "feed"))
        view.runtime.set("shown", .bool(true))
        view.updateNow()
        view.rustPage?.flushPendingSync()
        XCTAssertTrue(view.rustDeferredLayout)
        let scroll = try XCTUnwrap(view.scrollElement(id: "feed"))
        XCTAssertNotNil(scroll.scrollInstance)
        view.scroll(scroll, toOffset: 200, animated: false)
        view.rustPage?.flushPendingSync()
        XCTAssertEqual(scroll.scrollPosition, 200)
        XCTAssertTrue(view.rustDeferredLayout)
    }

    func testFarFlightHitsTheMovingRowAndReplacesItsTrack() throws {
        let (view, window, scroll) = try make()
        defer { window.close() }
        let linear = LoomTiming.named("linear")
        view.scroll(scroll, toOffset: 3200, animated: true, duration: 10, timing: linear)
        XCTAssertEqual(scroll.scrollOffset.y, 3200)
        let hit = view.hit(scroll, CGPoint(x: 100, y: 20)) { $0.style.id.hasPrefix("row_") == true }
        XCTAssertEqual(hit?.0.style.id, "row_70")
        let before = view.visualScrollOffset(of: scroll).y
        view.scroll(scroll, toOffset: 3000, animated: true, duration: 10, timing: linear)
        XCTAssertEqual(view.visualScrollOffset(of: scroll).y, before, accuracy: 2)
        view.scroll(scroll, toOffset: 0, animated: false)
        XCTAssertNil(view.scrollFlight(of: scroll))
    }

    func testFlightSamplesOnlyThePreparedWindows() throws {
        let (view, window, scroll) = try make()
        defer { window.close() }
        let layer = try XCTUnwrap(scroll.renderObject as? ScrollLayer)
        layer.content.speed = 0
        layer.content.timeOffset = 10
        view.scroll(scroll, toOffset: 12000, animated: true, duration: 1, timing: .named("linear"))
        let renders = view.renderer.renders
        let measures = view.layoutEngine.measureCount
        XCTAssertNil(view.element(id: "row_150"))
        for frame in 0..<60 {
            layer.content.timeOffset = 10 + Double(frame) / 60
            let expected = 11600 + CGFloat(frame) * 400 / 60
            XCTAssertEqual(view.visualScrollOffset(of: scroll).y, expected, accuracy: 0.01)
            XCTAssertEqual(scroll.scrollOffset.y, 12000)
            XCTAssertEqual(view.renderer.renders, renders)
            XCTAssertEqual(view.layoutEngine.measureCount, measures)
        }
        XCTAssertEqual(layer.content.animationKeys()?.filter { $0.hasPrefix("loom.scroll.") }.count, 1)
    }

    func testRepeatedDestinationJoinsTheExistingFlight() throws {
        let (view, window, scroll) = try make()
        defer { window.close() }
        view.scroll(scroll, toOffset: 3200, animated: true, duration: 2)
        var delay: Double?
        view.scheduleScrollCompletion = { interval, _ in delay = interval }
        var completed = false
        view.scroll(scroll, toOffset: 3200, animated: true) { _ in completed = true }
        XCTAssertFalse(completed)
        XCTAssertGreaterThan(try XCTUnwrap(delay), 1)
    }

    func testBottomFlightRetargetsOnInsertWithoutMovingItsDeadline() throws {
        let (view, window, scroll) = try make()
        defer { window.close() }
        view.scroll(scroll, toOffset: scroll.maxScrollOffset, animated: true, duration: 2, timing: .named("linear"))
        let end = CACurrentMediaTime() + (try XCTUnwrap(view.scrollFlight(of: scroll))).remaining
        let before = view.visualScrollOffset(of: scroll).y
        view.runtime.set("ids", .list((0..<401).map { .int($0) }))
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, scroll.maxScrollOffset, accuracy: 0.5)
        XCTAssertEqual(CACurrentMediaTime() + (try XCTUnwrap(view.scrollFlight(of: scroll))).remaining, end, accuracy: 0.001)
        XCTAssertEqual(view.visualScrollOffset(of: scroll).y, before, accuracy: 10)
    }

    func testADocumentUpdateDuringAnAnimatedScrollReportsNoScroll() throws {
        let (view, window, scroll) = try make()
        defer { window.close() }
        var reports = 0
        _ = view.addScrollObserver { _ in reports += 1 }
        view.scroll(scroll, toOffset: 3000, animated: true, duration: 0.4)
        XCTAssertGreaterThan(reports, 0, "the animated scroll itself is reported")
        pump(0.1)
        XCTAssertNotNil(view.scrollFlight(of: scroll))
        reports = 0
        update(view, 1)
        XCTAssertEqual(reports, 0, "re-rendering mid-animation is not a scroll")
        XCTAssertEqual(scroll.scrollOffset.y, 3000, accuracy: 0.5)
        XCTAssertEqual(view.element(id: "tick")?.style.text, "tick 1")
    }

    func testDocumentUpdatesKeepTheAnimatedScrollEndTime() throws {
        let (view, window, scroll) = try make()
        defer { window.close() }
        view.scroll(scroll, toOffset: 3000, animated: true, duration: 0.3)
        let end = CACurrentMediaTime() + (try XCTUnwrap(view.scrollFlight(of: scroll))).remaining
        let deadline = Date().addingTimeInterval(1.5)
        var tick = 0
        while CACurrentMediaTime() < end + 0.12, Date() < deadline {
            pump(0.03)
            tick += 1
            update(view, tick)
            if let flight = view.scrollFlight(of: scroll) {
                XCTAssertLessThanOrEqual(CACurrentMediaTime() + flight.remaining, end + 0.001, "update \(tick) moved the end of the scroll")
            }
        }
        XCTAssertGreaterThan(tick, 5)
        XCTAssertNil(view.scrollFlight(of: scroll), "the scroll ended on time while updates kept coming")
        XCTAssertEqual(scroll.scrollOffset.y, 3000, accuracy: 0.5)
    }

    func testAnInstantScrollDuringAnAnimatedScrollIsNotUndoneByTheNextUpdate() throws {
        let (view, window, scroll) = try make()
        defer { window.close() }
        view.scroll(scroll, toOffset: 3000, animated: true, duration: 0.4)
        pump(0.1)
        XCTAssertNotNil(view.scrollFlight(of: scroll))
        view.scroll(scroll, toOffset: 600, animated: false)
        XCTAssertEqual(scroll.scrollOffset.y, 600, accuracy: 0.5)
        update(view, 1)
        XCTAssertEqual(scroll.scrollOffset.y, 600, accuracy: 0.5, "the update kept the instant scroll")
        pump(0.5)
        update(view, 2)
        XCTAssertEqual(scroll.scrollOffset.y, 600, accuracy: 0.5)
    }

    func testAnUpdateDuringAnAnimatedScrollStillLandsOnTheTarget() throws {
        let (view, window, scroll) = try make()
        defer { window.close() }
        let display = ListTestRenderer.offscreen(view.layer)
        defer { withExtendedLifetime(display) {} }
        view.scroll(scroll, toOffset: 3000, animated: true, duration: 0.3)
        pump(0.08)
        update(view, 1)
        XCTAssertEqual(scroll.scrollOffset.y, 3000, accuracy: 0.5)
        XCTAssertNotNil(view.scrollFlight(of: scroll), "the resumed scroll is still animating")
        pump(0.4)
        XCTAssertNil(view.scrollFlight(of: scroll))
        XCTAssertEqual(scroll.scrollOffset.y, 3000, accuracy: 0.5)
    }
}
