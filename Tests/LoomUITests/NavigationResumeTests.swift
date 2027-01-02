import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class NavigationResumeTests: LoomUITestCase {
    private func make(trust: LoomTrust = .untrusted) throws -> (LoomMacPageView, NSWindow, Element) {
        hold(LoomFrameClock.assumeVisible, true) { LoomFrameClock.assumeVisible = $0 }
        let view = try openPage(#"""
        state ids = range(0, 400)
        state tick = 0
        ZStack(alignment: .topLeading) {
            ScrollView {
                List(spacing: 0) {
                    for i in ids key i {
                        Rect().fill(i % 2 == 0 ? "#3366cc" : "#66cc33").frame(height: 40).fillWidth().onTap { tick = i }.id("row_\(i)")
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

    private func replaceDuringJump(replaceAgain: Bool) throws {
        let (view, window, scroll) = try make(trust: .app)
        defer { window.close() }
        var answers: [Bool] = []
        let context = LoomUIContext(theme: .dark, localize: { $0 })
        let next = try LoomCompiler.compile("ScrollView { Rect().frame(height: 4000) }.fillWidth().fillHeight()")
        let last = try LoomCompiler.compile(#"ScrollView { Rect().frame(height: 3000) }.fillWidth().fillHeight().id("third")"#)
        view.jumpRows(in: "feed", to: 200, duration: 1) { landed in
            answers.append(landed)
            XCTAssertEqual(view.runtime.document, next)
            XCTAssertTrue(view.theme.isDark)
            if replaceAgain {
                view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: last)
            } else {
                view.updateNow()
                view.jumpRows(in: "", to: 150, duration: 1) { answers.append($0) }
            }
        }
        XCTAssertTrue(answers.isEmpty)
        view.updateNow()
        let oldOffset = scroll.scrollPosition
        view.update(context: context, document: next)
        XCTAssertEqual(answers, [false])
        XCTAssertEqual(view.runtime.document, replaceAgain ? last : next)
        XCTAssertEqual(view.theme.isDark, !replaceAgain)
        view.updateNow()
        _ = view.display.advance(to: Date().timeIntervalSince1970 + 2)
        view.needsLayout = true
        view.updateNow()
        XCTAssertEqual(answers, replaceAgain ? [false] : [false, true])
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
        let view = try openPage("""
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
        view.jumpRows(in: "feed", to: 200, duration: 0)
        view.updateNow()
        XCTAssertEqual(view.pageScroll?.scrollOffset.y, 200)
    }

    func testFarFlightHitsTheMovingRowAndReplacesItsTrack() throws {
        let (view, window, _) = try make()
        defer { window.close() }
        view.jumpRows(in: "feed", to: 3200, duration: 10, timing: .named("linear"))
        view.updateNow()
        XCTAssertEqual(LoomPageScroll(view.session.handle)?.goal, 3200)
        XCTAssertEqual(view.interactiveRegion(at: CGPoint(x: 100, y: 20))?.id, "row_70")
        let before = try XCTUnwrap(view.pageScroll).scrollOffset.y
        view.jumpRows(in: "feed", to: 3000, duration: 10, timing: .named("linear"))
        view.updateNow()
        XCTAssertEqual(try XCTUnwrap(view.pageScroll).scrollOffset.y, before, accuracy: 2)
        view.jumpRows(in: "feed", to: 0, duration: 0)
        XCTAssertNil(LoomPageScroll(view.session.handle)?.goal)
    }

    func testFlightSamplesOnlyThePreparedWindows() throws {
        let (view, window, _) = try make()
        defer { window.close() }
        view.jumpRows(in: "feed", to: 12000, duration: 1, timing: .named("linear"))
        view.updateNow()
        let start = Date().timeIntervalSince1970
        let passes = view.renderPasses
        XCTAssertNil(view.element(id: "row_150"))
        for frame in 0..<60 {
            _ = view.display.advance(to: start + Double(frame) / 60)
            let scroll = try XCTUnwrap(LoomPageScroll(view.session.handle))
            XCTAssertEqual(scroll.scrollOffset.y, 11600 + CGFloat(frame) * 400 / 60, accuracy: 1)
            XCTAssertEqual(scroll.goal, 12000)
            XCTAssertEqual(view.renderPasses, passes)
        }
    }

    func testRepeatedDestinationJoinsTheExistingFlight() throws {
        let (view, window, _) = try make()
        defer { window.close() }
        view.jumpRows(in: "feed", to: 3200, duration: 2)
        view.updateNow()
        let start = Date().timeIntervalSince1970
        var completed: Bool?
        view.jumpRows(in: "feed", to: 3200, duration: 0.3) { completed = $0 }
        view.updateNow()
        _ = view.display.advance(to: start + 1)
        XCTAssertNil(completed)
        _ = view.display.advance(to: start + 2.01)
        XCTAssertEqual(completed, true)
    }

    func testBottomFlightRetargetsOnInsertWithoutMovingItsDeadline() throws {
        let (view, window, scroll) = try make()
        defer { window.close() }
        view.jumpRows(in: "feed", to: scroll.maxScrollOffset, duration: 2, timing: .named("linear"))
        view.updateNow()
        let start = Date().timeIntervalSince1970
        let before = try XCTUnwrap(view.pageScroll).scrollOffset.y
        set(view, "ids", .list((0..<401).map { .int($0) }))
        let changed = try XCTUnwrap(LoomPageScroll(view.session.handle))
        XCTAssertEqual(changed.goal, changed.maxScrollOffset)
        XCTAssertEqual(changed.scrollOffset.y, before, accuracy: 10)
        _ = view.display.advance(to: start + 2.001)
        XCTAssertNil(LoomPageScroll(view.session.handle)?.goal)
        XCTAssertEqual(view.pageScroll?.scrollOffset.y, changed.maxScrollOffset)
    }

    func testADocumentUpdateDuringAnAnimatedScrollReportsNoScroll() throws {
        let (view, window, _) = try make()
        defer { window.close() }
        var reports = 0
        view.followPageScroll { _ in reports += 1 }
        view.jumpRows(in: "feed", to: 3000, duration: 0.4)
        view.updateNow()
        _ = view.display.advance(to: Date().timeIntervalSince1970 + 0.1)
        XCTAssertGreaterThan(reports, 0)
        reports = 0
        set(view, "tick", .int(1))
        XCTAssertEqual(reports, 0)
        XCTAssertEqual(LoomPageScroll(view.session.handle)?.goal, 3000)
        XCTAssertEqual(view.element(id: "tick")?.style.text, "tick 1")
    }

    func testDocumentUpdatesKeepTheAnimatedScrollEndTime() throws {
        let (view, window, _) = try make()
        defer { window.close() }
        view.jumpRows(in: "feed", to: 3000, duration: 0.3)
        view.updateNow()
        let start = Date().timeIntervalSince1970
        for tick in 1...9 {
            _ = view.display.advance(to: start + 0.03 * Double(tick))
            set(view, "tick", .int(tick))
            XCTAssertEqual(LoomPageScroll(view.session.handle)?.goal, 3000)
        }
        _ = view.display.advance(to: start + 0.301)
        XCTAssertNil(LoomPageScroll(view.session.handle)?.goal)
        XCTAssertEqual(view.pageScroll?.scrollOffset.y, 3000)
    }

    func testAnInstantScrollDuringAnAnimatedScrollIsNotUndoneByTheNextUpdate() throws {
        let (view, window, _) = try make()
        defer { window.close() }
        view.jumpRows(in: "feed", to: 3000, duration: 0.4)
        view.updateNow()
        let start = Date().timeIntervalSince1970
        _ = view.display.advance(to: start + 0.1)
        XCTAssertNotNil(LoomPageScroll(view.session.handle)?.goal)
        view.jumpRows(in: "feed", to: 600, duration: 0)
        XCTAssertEqual(view.pageScroll?.scrollOffset.y, 600)
        set(view, "tick", .int(1))
        XCTAssertEqual(view.pageScroll?.scrollOffset.y, 600)
        _ = view.display.advance(to: start + 0.6)
        set(view, "tick", .int(2))
        XCTAssertEqual(view.pageScroll?.scrollOffset.y, 600)
    }

    func testAnUpdateDuringAnAnimatedScrollStillLandsOnTheTarget() throws {
        let (view, window, _) = try make()
        defer { window.close() }
        view.jumpRows(in: "feed", to: 3000, duration: 0.3)
        view.updateNow()
        let start = Date().timeIntervalSince1970
        _ = view.display.advance(to: start + 0.08)
        set(view, "tick", .int(1))
        XCTAssertEqual(LoomPageScroll(view.session.handle)?.goal, 3000)
        _ = view.display.advance(to: start + 0.4)
        XCTAssertNil(LoomPageScroll(view.session.handle)?.goal)
        XCTAssertEqual(view.pageScroll?.scrollOffset.y, 3000)
    }
}
