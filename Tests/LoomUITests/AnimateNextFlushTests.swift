import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class AnimateNextFlushTests: XCTestCase {
    private func make() throws -> LoomMacPageView {
        let view = try openPage(#"""
        state first = 40
        ScrollView {
            VStack(spacing: 0) {
                Rect().frame(height: first).fillWidth().id("first")
                Rect().frame(height: 40).fillWidth().id("second")
            }
        }
        """#, width: 300, height: 400, encoded: true)
        view.structuralAnimation = 0
        view.updateNow()
        return view
    }

    func testTheNextFlushAnimatesWithTheGivenDurationOnly() throws {
        let view = try make()
        view.runtime.set("first", .int(80))
        XCTAssertEqual((view.session.askedCurve?.duration ?? 0), 0)
        view.updateNow()
        view.runtime.animateNextFlush(0.3)
        view.runtime.set("first", .int(120))
        XCTAssertEqual((view.session.askedCurve?.duration ?? 0), 0.3)
        view.updateNow()
        XCTAssertNotNil(view.attachmentLayer(id: "second")?.animationKeys())
        view.runtime.set("first", .int(40))
        XCTAssertEqual((view.session.askedCurve?.duration ?? 0), 0)
        view.updateNow()
    }

    func testTheNextFlushSlidesSiblingsOnTheGivenSpring() throws {
        let view = try make()
        let spring = LoomCurve(kind: .spring(mass: 1, stiffness: 555.027, damping: 47.118, springDuration: 0.5), duration: 0.5, delay: 0)
        view.runtime.animateNextFlush(0.5, curve: spring)
        view.runtime.set("first", .int(120))
        XCTAssertEqual(view.session.askedCurve, spring)
        view.updateNow()
        let layer = try XCTUnwrap(view.attachmentLayer(id: "second"))
        let slides = (layer.animationKeys() ?? []).compactMap { layer.animation(forKey: $0) as? CABasicAnimation }
        XCTAssertTrue(slides.contains { $0 is CASpringAnimation }, "keys \(layer.animationKeys() ?? [])")
        view.runtime.set("first", .int(40))
        XCTAssertNil(view.session.askedCurve)
        view.updateNow()
    }

    func testTheNextFlushMovesHostedViewsOnTheGivenSpring() throws {
        let probe = EmptyControl(layerBacked: true)
        let view = try openPage(#"""
        state first = 40
        ScrollView {
            VStack(spacing: 0) {
                Rect().frame(height: first).fillWidth().id("first")
                Media("probe").frame(width: 100, height: 40).id("second")
            }
        }
        """#, width: 300, height: 400, trust: .app, encoded: true)
        view.media = { _, _ in probe }
        view.structuralAnimation = 0
        view.updateNow()
        let spring = LoomCurve(kind: .spring(mass: 1, stiffness: 555.027, damping: 47.118, springDuration: 0.5), duration: 0.5, delay: 0)
        view.runtime.animateNextFlush(0.5, curve: spring)
        view.runtime.set("first", .int(120))
        view.updateNow()
        let layer = try XCTUnwrap(probe.view.layer)
        let animations = (layer.animationKeys() ?? []).compactMap { layer.animation(forKey: $0) }
        XCTAssertTrue(animations.contains { $0 is CASpringAnimation }, "keys \(layer.animationKeys() ?? [])")
    }

    func testTheCurveFollowsTheLongestDurationRequestedForTheFlush() throws {
        let view = try make()
        let spring = LoomCurve(kind: .spring(mass: 1, stiffness: 555.027, damping: 47.118, springDuration: 0.5), duration: 0.5, delay: 0)
        view.runtime.animateNextFlush(0.5, curve: spring)
        view.runtime.animateNextFlush(0.8)
        view.runtime.set("first", .int(120))
        XCTAssertEqual((view.session.askedCurve?.duration ?? 0), 0.8)
        XCTAssertEqual(view.session.askedCurve?.duration, 0.8)
        XCTAssertEqual(view.session.askedCurve?.kind, spring.kind)
        view.updateNow()
    }

    func testAFlushWithoutACurveSlidesOnEaseOut() throws {
        let view = try make()
        view.runtime.animateNextFlush(0.3)
        view.runtime.set("first", .int(120))
        XCTAssertNil(view.session.pendingAnimationCurve)
        view.updateNow()
        let layer = try XCTUnwrap(view.attachmentLayer(id: "second"))
        let slides = (layer.animationKeys() ?? []).compactMap { layer.animation(forKey: $0) as? CABasicAnimation }
        XCTAssertFalse(slides.isEmpty)
        XCTAssertFalse(slides.contains { $0 is CASpringAnimation })
    }

    func testNonPositiveDurationsAreIgnored() throws {
        let view = try make()
        view.runtime.animateNextFlush(0)
        view.runtime.animateNextFlush(-1)
        view.runtime.animateNextFlush(.nan)
        view.runtime.set("first", .int(80))
        XCTAssertEqual((view.session.askedCurve?.duration ?? 0), 0)
        view.updateNow()
    }

    func testAFlushWithoutChangesClearsIt() throws {
        let view = try make()
        view.runtime.animateNextFlush(0.3)
        view.updateNow()
        view.runtime.set("first", .int(80))
        XCTAssertEqual((view.session.askedCurve?.duration ?? 0), 0)
        view.updateNow()
    }
}
