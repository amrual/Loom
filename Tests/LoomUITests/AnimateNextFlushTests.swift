import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class AnimateNextFlushTests: LoomUITestCase {
    private let spring = LoomCurve(kind: .spring(mass: 1, stiffness: 555.027, damping: 47.118, springDuration: 0.5), duration: 0.5, delay: 0)

    private func make(_ probe: EmptyControl? = nil) throws -> LoomMacPageView {
        hold(LoomFrameClock.assumeVisible, true) { LoomFrameClock.assumeVisible = $0 }
        let second = probe == nil ? "Rect().fill(.accent)" : "Media(\"probe\")"
        let document = try LoomCompiler.compile("""
        state first = 40
        ScrollView {
            VStack(spacing: 0) {
                Rect().fill(.accent).frame(height: first).fillWidth().id("first")
                \(second).frame(width: 100, height: 40).id("second")
            }
        }
        """)
        let view = openPage(document: try Document(data: document.encoded()), frame: CGRect(x: 0, y: 0, width: 300, height: 400),
                        media: { _, _ in probe }, trust: .app)
        keepWindow(view)
        view.updateNow()
        return view
    }

    func testTheNextFlushAnimatesWithTheGivenDurationOnly() throws {
        let view = try make()
        set(view, "first", .int(80))
        func top() throws -> CGFloat { try XCTUnwrap(view.pageRect(id: "second")).minY }
        XCTAssertEqual(try top(), 80)
        view.session.animateNextFlush(0.3)
        set(view, "first", .int(120))
        let start = Date().timeIntervalSince1970
        _ = view.display.advance(to: start + 0.15)
        let halfway = try top()
        XCTAssertGreaterThan(halfway, 80)
        XCTAssertLessThan(halfway, 120)
        _ = view.display.advance(to: start + 0.301)
        XCTAssertEqual(try top(), 120)
        set(view, "first", .int(40))
        _ = view.display.advance(to: start + 0.502)
        XCTAssertEqual(try top(), 40)
    }

    func testTheNextFlushSlidesSiblingsOnTheGivenSpring() throws {
        let view = try make()
        view.session.animateNextFlush(0.5, curve: spring)
        set(view, "first", .int(120))
        func top() throws -> CGFloat { try XCTUnwrap(view.pageRect(id: "second")).minY }
        XCTAssertEqual(try top(), 40, accuracy: 1)
        let start = Date().timeIntervalSince1970
        _ = view.display.advance(to: start + 0.04)
        let midway = try top()
        XCTAssertGreaterThan(midway, 40)
        XCTAssertLessThan(midway, 120)
        _ = view.display.advance(to: start + 0.501)
        XCTAssertEqual(try top(), 120)
        set(view, "first", .int(40))
        _ = view.display.advance(to: start + 0.502)
        XCTAssertEqual(try top(), 40)
    }

    func testTheNextFlushMovesHostedViewsOnTheGivenSpring() throws {
        let probe = EmptyControl(layerBacked: true, followsMotion: true)
        let view = try make(probe)
        view.session.animateNextFlush(0.5, curve: spring)
        set(view, "first", .int(120))
        _ = view.display.advance(to: Date().timeIntervalSince1970 + 0.04)
        let shown = try XCTUnwrap(view.pageRect(id: "second"))
        XCTAssertGreaterThan(shown.minY, 40)
        XCTAssertLessThan(shown.minY, 120)
        XCTAssertTrue(probe.view.isDescendant(of: view))
        _ = view.display.advance(to: Date().timeIntervalSince1970 + 0.5)
        XCTAssertEqual(probe.view.frame.minY, 120)
    }

    func testTheCurveFollowsTheLongestDurationRequestedForTheFlush() throws {
        let view = try make()
        view.session.animateNextFlush(0.5, curve: spring)
        view.session.animateNextFlush(0.8)
        let request = view.session.takeAnimation()
        XCTAssertEqual(request.duration, 0.8)
        XCTAssertEqual(request.curve?.duration, 0.8)
        XCTAssertEqual(request.curve?.kind, spring.kind)
    }

    func testAFlushWithoutACurveSlidesOnEaseOut() throws {
        let view = try make()
        view.session.animateNextFlush(0.3)
        let request = view.session.takeAnimation()
        XCTAssertNil(request.curve)
        XCTAssertEqual(request.duration, 0.3)
        XCTAssertEqual(view.session.takeRustCurve()?.kind, .timing("easeOut"))
    }

    func testNonPositiveDurationsAreIgnored() throws {
        let view = try make()
        view.session.animateNextFlush(0)
        view.session.animateNextFlush(-1)
        view.session.animateNextFlush(.nan)
        set(view, "first", .int(80))
        XCTAssertEqual(try XCTUnwrap(view.pageRect(id: "second")).minY, 80)
    }

    func testAFlushWithoutChangesClearsIt() throws {
        let view = try make()
        view.session.animateNextFlush(0.3)
        _ = view.session.flush()
        set(view, "first", .int(80))
        XCTAssertEqual(try XCTUnwrap(view.pageRect(id: "second")).minY, 80)
    }
}
