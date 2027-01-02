import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class AnimatedScrollUpdateTests: LoomUITestCase {
    private let sections = """
    import scroll
    state tick = 0
    state offset = 0
    state section = 0
    state seen = []
    state told = 0
    VStack(spacing: 0) {
        Text("tick \\(tick) section \\(section) told \\(told)").frame(height: 20).id("label")
        ScrollView(.horizontal) {
            HStack(spacing: 0) { for i in range(16) key i { Text("\\(i)").frame(width: 80, height: 30).id("tab_\\(i)") } }
        }.fillWidth().frame(height: 30).id("tabs")
        ScrollView(offset: $offset) {
            List(spacing: 0) {
                for i in range(400) key i { Text("Row \\(i)").frame(height: 40).fillWidth().id("row_\\(i)") }
            }.fillWidth()
        }.fillWidth().grow(1).onChange(of: floor(offset / 1000)) {
            section = newValue
            seen.append(newValue)
            emit("section", newValue)
            scroll.to("tab_\\(newValue)", "center", false)
        }.id("feed")
    }.fillWidth().fillHeight()
    """

    func testAHandlerThatFollowsTheOffsetDoesNotUpdateTheViewUntilTheScrollEnds() throws {
        let view = try host(sections)
        let scroll = try XCTUnwrap(view.element(id: "feed"))
        let clock = view.frameClock
        for (jump, target) in [8000, 900, 5200].enumerated() {
            clock.advanceManual(to: Double(jump * 10 + 1))
            view.jumpRows(in: scroll.style.id, to: CGFloat(target), duration: 1)
            clock.advanceManual(to: clock.frameTarget + 0.1)
            let count = updates(of: view) {
                view.runtime.set("tick", .int(jump + 1))
                turnMainQueue()
            }
            XCTAssertLessThan(count, 10, "one change during the scroll to \(target)")
            XCTAssertEqual(view.shownScroll(in: scroll.style.id)?.jumps, true)
            XCTAssertEqual(try XCTUnwrap(view.shownScroll(in: scroll.style.id)).rest, CGFloat(target), accuracy: 0.5)
            XCTAssertEqual(text(view, "label"), "tick \(jump + 1) section \(target / 1000) told \(target / 1000)")
        }
        XCTAssertEqual(view.runtime.value(of: "seen"), .list([.int(8), .int(0), .int(5)]))
    }

    func testChangesDuringAnimatedScrollsEndLikeInstantScrolls() throws {
        let animated = try host(sections), instant = try host(sections)
        let flying = try XCTUnwrap(animated.element(id: "feed")), still = try XCTUnwrap(instant.element(id: "feed"))
        let clock = animated.frameClock
        var rng = FuzzRNG(seed: 7)
        for jump in 0..<20 {
            let start = Double(jump * 10 + 1), target = CGFloat(rng.int(0...15_600))
            let moments = (0..<rng.int(1...3)).map { _ in rng.unit() }.sorted()
            clock.advanceManual(to: start)
            animated.jumpRows(in: flying.style.id, to: target, duration: 1)
            for (change, moment) in moments.enumerated() {
                clock.advanceManual(to: start + moment)
                let count = updates(of: animated) {
                    animated.runtime.set("tick", .int(jump * 10 + change))
                    turnMainQueue()
                }
                XCTAssertLessThan(count, 10, "jump \(jump), change \(change)")
            }
            clock.advanceManual(to: start + 2)
            XCTAssertEqual(animated.shownScroll(in: flying.style.id)?.jumps, false)
            instant.scroll(still, toOffset: target, animated: false)
            instant.runtime.set("tick", .int(jump * 10 + moments.count - 1))
            turnMainQueue()
            XCTAssertEqual(state(animated), state(instant), "jump \(jump)")
            XCTAssertEqual(visibleRows(animated), visibleRows(instant), "jump \(jump)")
        }
        let moved = try XCTUnwrap(picture(animated)), jumped = try XCTUnwrap(picture(instant))
        XCTAssertEqual(moved.count, jumped.count)
        XCTAssertLessThanOrEqual(zip(moved, jumped).lazy.map { abs(Int($0) - Int($1)) }.max() ?? 0, 16, "only the edges of letters may differ")
    }

    func testTheDocumentKnowsWhereTheListIsAfterJumpsToRowsOfOtherHeights() throws {
        let view = try host("""
        state offset = 0
        state section = 0
        VStack(spacing: 0) {
            Text("section \\(section)").frame(height: 20).id("label")
            ScrollView(offset: $offset) {
                List(spacing: 0) {
                    for i in range(400) key i { Text("Row \\(i)").frame(height: 24 + (i % 4) * 8).fillWidth().id("row_\\(i)") }
                }.fillWidth()
            }.fillWidth().grow(1).onChange(of: floor(offset / 100)) { section = newValue }.id("feed")
        }.fillWidth().fillHeight()
        """)
        let scroll = try XCTUnwrap(view.element(id: "feed"))
        let clock = view.frameClock
        var corrected = 0
        for (jump, target) in [1736, 4122, 9584, 6200].enumerated() {
            clock.advanceManual(to: Double(jump * 10 + 1))
            let count = updates(of: view) {
                view.jumpRows(in: scroll.style.id, to: CGFloat(target), duration: jump % 2 == 0 ? 1 : 0)
                clock.advanceManual(to: clock.frameTarget + 2)
                turnMainQueue { slot(view, "offset").asDouble == Double(scroll.scrollOffset.y) }
            }
            XCTAssertLessThan(count, 10, "jump to \(target)")
            if scroll.scrollOffset.y != CGFloat(target) { corrected += 1 }
            XCTAssertEqual(view.runtime.value(of: "offset")?.asDouble ?? 0, Double(scroll.scrollOffset.y), accuracy: 0.01, "jump to \(target)")
            XCTAssertEqual(text(view, "label"), "section \(Int(scroll.scrollOffset.y / 100))")
        }
        XCTAssertGreaterThan(corrected, 0, "the rows have other heights than the list expected")
    }

    private func host(_ source: String) throws -> LoomMacPageView {
        let view = try openPage(source, width: 300, height: 400, trust: .app, encoded: true)
        keepWindow(view)
        view.frameClock.useManualTime(period: 1.0 / 60)
        view.onEmit = { [weak view] _, values in DispatchQueue.main.async { view?.runtime.set("told", values[0]) } }
        view.updateNow()
        return view
    }

    private func turnMainQueue(until done: () -> Bool = { true }) {
        for turn in 0..<200 where turn < 6 || !done() { awaitMain(after: turn < 6 ? nil : 0.01) }
    }

    private func updates(of view: LoomMacPageView, _ changes: () -> Void) -> Int {
        var count = 0
        view.onUpdate = { _ in
            count += 1
            if count == 50 { view.frameClock.advanceManual(to: view.frameClock.frameTarget + 2) }
        }
        defer { view.onUpdate = nil }
        changes()
        return count
    }

    private func text(_ view: LoomMacPageView, _ id: String) -> String? { view.element(id: id)?.style.text }

    private func state(_ view: LoomMacPageView) -> [String] {
        view.runtime.document.state.map { "\($0.name) = \(view.runtime.value(of: $0.name) ?? .null)" }
    }

    private func visibleRows(_ view: LoomMacPageView) -> [String] {
        var out: [String] = []
        func visit(_ element: Element) {
            let frame = element.frame
            if !element.isLazy, frame.intersects(view.bounds) { out.append("\(element.kind) \(element.style.id) \(frame) \(element.scrollOffset) \(element.style.text)") }
            element.children.forEach(visit)
        }
        visit(view.tree)
        return out.sorted()
    }

    private func picture(_ view: LoomMacPageView) -> Data? {
        view.window.flatMap { LoomHeadless.image(of: $0) }?.dataProvider?.data as Data?
    }
}
