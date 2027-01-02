import AppKit
import XCTest
@testable import LoomNavigation

final class LoomPageTransitionTests: XCTestCase {
    override func tearDown() {
        LoomNavigationStage.sectionMotion = nil
        LoomNavigationStage.headerMotion = LoomNavigationStage.standardHeaderMotion
        super.tearDown()
    }

    private let geometry = LoomStageGeometry(width: 800)

    func testSlotInsetsScaleTheDuration() {
        let slot = LoomStageGeometry(width: 800, slotLeading: 240)
        let motion = slot.settling(base: 0.4)
        XCTAssertEqual(motion.plan.duration, 0.52, accuracy: 0.0001)
        XCTAssertNil(motion.timing)
    }

    func testSkinSectionMotionSetsTheShiftDurationAndCurve() {
        let timing = CAMediaTimingFunction(name: .easeOut)
        LoomNavigationStage.sectionMotion = LoomSectionMotion(duration: 0.25, timing: timing, shift: 60)
        let motion = LoomStageGeometry(width: 800, slotLeading: 240).settling(base: 0.4)
        XCTAssertEqual(motion.plan.duration, 0.25, accuracy: 0.0001)
        XCTAssertEqual(motion.plan.outgoing_to, -60)
        XCTAssertTrue(motion.timing === timing)
    }

    func testZeroDurationStopsAnInFlightSlideAndFade() throws {
        let page = NSView(frame: NSRect(x: 0, y: 12, width: 800, height: 600))
        page.wantsLayer = true
        let layer = try XCTUnwrap(page.layer)
        LoomNavigationStage.move(page, to: 200, duration: 1, curve: .linear)
        LoomNavigationStage.fade(page, to: 0.5, duration: 1, curve: .linear)
        XCTAssertNotNil(layer.animation(forKey: "position"))
        XCTAssertNotNil(layer.animation(forKey: "opacity"))
        var completions: [Bool] = []
        LoomNavigationStage.move(page, to: 40, duration: 0) { completions.append($0) }
        LoomNavigationStage.fade(page, to: 1, duration: 0)
        XCTAssertNil(layer.animation(forKey: "position"))
        XCTAssertNil(layer.animation(forKey: "opacity"))
        XCTAssertEqual(page.frame.origin, NSPoint(x: 40, y: 12))
        XCTAssertEqual(layer.opacity, 1)
        XCTAssertEqual(completions, [true])
    }

    func testSwipeMovesBothPagesAndFadesTheActiveOne() {
        let stage = LoomNavigationStage(frame: NSRect(x: 0, y: 0, width: 800, height: 600))
        let active = NSView(frame: NSRect(x: 0, y: 0, width: 800, height: 600))
        let previous = NSView(frame: NSRect(x: -267, y: 0, width: 800, height: 600))
        active.wantsLayer = true
        previous.wantsLayer = true
        stage.addSubview(active)
        let swipe = LoomSwipeBack()
        swipe.begin(on: stage, active: LoomPage(view: active, backdrop: NSView(), opaque: true), previous: LoomPage(view: previous, backdrop: NSView(), opaque: false))
        XCTAssertTrue(stage.subviews.first === previous)
        XCTAssertEqual(previous.layer?.sublayers?.count, 1)

        let available = swipe.update(on: stage, delta: 200, geometry: geometry, active: active, activeMetrics: .init(), previous: previous, previousMetrics: .init(insetLeft: 2))
        XCTAssertEqual(available, 200)
        XCTAssertEqual(active.frame.minX, 200)
        XCTAssertEqual(previous.frame.minX, -267 + 200 / 3 + 2, accuracy: 0.001)
        XCTAssertEqual(active.layer?.opacity ?? 1, 0.5, accuracy: 0.001)

        swipe.removeUnderlays()
        XCTAssertTrue(previous.layer?.sublayers?.isEmpty != false)
    }

    func testCancelledSwipeSettlesWhereTheSwipeStartedWithTheSkinsMotion() {
        let stage = LoomNavigationStage(frame: NSRect(x: 0, y: 0, width: 800, height: 600))
        let active = NSView(frame: NSRect(x: 0, y: 0, width: 800, height: 600))
        let previous = NSView(frame: NSRect(x: -267, y: 0, width: 800, height: 600))
        active.wantsLayer = true
        stage.addSubview(active)
        let swipe = LoomSwipeBack()
        swipe.begin(on: stage, active: LoomPage(view: active, backdrop: NSView(), opaque: true), previous: LoomPage(view: previous, backdrop: NSView(), opaque: true))
        _ = swipe.update(on: stage, delta: 200, geometry: geometry, active: active, activeMetrics: .init(), previous: previous, previousMetrics: .init())
        swipe.cancel(on: stage, geometry: geometry, active: active, activeMetrics: .init(), previous: previous, previousMetrics: .init(), duration: 0.4, curve: nil, animated: false, previousStillHidden: { false })
        XCTAssertEqual(active.frame.minX, 0)
        XCTAssertEqual(previous.frame.minX, -267)

        LoomNavigationStage.sectionMotion = LoomSectionMotion(duration: 0.25, timing: CAMediaTimingFunction(name: .easeOut), shift: 60)
        let start = swipe.update(on: stage, delta: 0, geometry: geometry, active: active, activeMetrics: .init(), previous: previous, previousMetrics: .init())
        XCTAssertEqual(start, 0)
        XCTAssertEqual(previous.frame.minX, -60)
        _ = swipe.update(on: stage, delta: 300, geometry: geometry, active: active, activeMetrics: .init(), previous: previous, previousMetrics: .init())
        swipe.cancel(on: stage, geometry: geometry, active: active, activeMetrics: .init(), previous: previous, previousMetrics: .init(), duration: 0.4, curve: nil, animated: true, previousStillHidden: { false })
        XCTAssertEqual(previous.frame.minX, -60)
        XCTAssertEqual(active.frame.minX, 0)
        let settle = active.layer?.animation(forKey: "position") as? CABasicAnimation
        XCTAssertEqual(settle?.duration ?? 0, 0.25, accuracy: 0.0001)
    }

    func testImmediatePageResizeClearsThePreviousHeaderMotion() throws {
        let stage = LoomNavigationStage(frame: NSRect(x: 0, y: 0, width: 800, height: 600))
        let page = NSView(frame: stage.bounds)
        page.wantsLayer = true
        stage.addSubview(page)
        let layer = try XCTUnwrap(page.layer)
        let target = NSRect(x: 0, y: 48, width: 800, height: 570)
        stage.setPageFrame(target, for: page, animated: true)
        XCTAssertNotNil(layer.animation(forKey: "loom.header.position"))
        XCTAssertNotNil(layer.animation(forKey: "loom.header.bounds"))
        stage.setPageFrame(target, for: page, animated: false)
        XCTAssertNotNil(layer.animation(forKey: "loom.header.position"))
        XCTAssertNotNil(layer.animation(forKey: "loom.header.bounds"))
        var resized = target
        resized.size.width = 720
        stage.setPageFrame(resized, for: page, animated: false)
        XCTAssertEqual(page.frame, resized)
        XCTAssertNil(layer.animation(forKey: "loom.header.position"))
        XCTAssertNil(layer.animation(forKey: "loom.header.bounds"))
    }

    func testDismissedHeaderSlidesAboveTheStageWithTheHeaderMotionThenLeaves() {
        let stage = LoomNavigationStage(frame: NSRect(x: 0, y: 0, width: 800, height: 600))
        let still = NSView(frame: NSRect(x: 0, y: 0, width: 800, height: 40))
        stage.addSubview(still)
        LoomNavigationStage.dismissHeader(still, height: 40, animated: false)
        XCTAssertNil(still.superview)

        let header = NSView(frame: NSRect(x: 0, y: 10, width: 800, height: 40))
        header.wantsLayer = true
        stage.addSubview(header)
        LoomNavigationStage.dismissHeader(header, height: 40, animated: true)
        let slide = header.layer?.animation(forKey: "position") as? CABasicAnimation
        XCTAssertEqual(slide?.duration ?? 0, LoomNavigationStage.headerMotion.duration, accuracy: 0.0001)
        let from = (slide?.fromValue as? NSValue)?.pointValue ?? .zero
        let to = (slide?.toValue as? NSValue)?.pointValue ?? .zero
        XCTAssertEqual(to.y - from.y, -50)
        XCTAssertTrue(header.superview === stage)
    }

    func testHeaderShownAgainDuringItsDismissalStaysOnTheStage() {
        assertHeaderSurvivesItsDismissal { header, frame in
            header.frame = frame
        }
    }

    func testHeaderShownAgainWithItsOwnPositionAnimationStaysOnTheStage() {
        assertHeaderSurvivesItsDismissal { header, frame in
            XCTAssertNotNil(header.layer?.animation(forKey: "position"))
            header.frame = frame
            let show = CABasicAnimation("position", from: NSValue(point: NSPoint(x: frame.minX, y: -frame.height)), seconds: LoomNavigationStage.headerMotion.duration)
            header.layer?.add(show, forKey: "position")
        }
    }

    private func assertHeaderSurvivesItsDismissal(place: (NSView, NSRect) -> Void, file: StaticString = #filePath, line: UInt = #line) {
        let stage = LoomNavigationStage(frame: NSRect(x: 0, y: 0, width: 800, height: 600))
        let window = makeWindow(stage)
        window.orderFront(nil)
        defer { window.close() }
        let shown = NSView(frame: NSRect(x: 0, y: 0, width: 800, height: 40))
        let dismissed = NSView(frame: NSRect(x: 0, y: 40, width: 800, height: 40))
        for header in [shown, dismissed] {
            header.wantsLayer = true
            stage.addSubview(header)
        }
        CATransaction.flush()
        for header in [shown, dismissed] {
            LoomNavigationStage.dismissHeader(header, height: 40, animated: true)
        }
        CATransaction.flush()

        let headers = [LoomNavigationStage.Header(view: shown, height: 40, realHeight: 40)]
        stage.layoutHeaders(headers, x: 0, width: 800, place: place)
        stage.raiseHeaders(headers)
        let deadline = Date().addingTimeInterval(5)
        while dismissed.superview != nil, Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
        }
        RunLoop.main.run(until: Date().addingTimeInterval(0.1))

        XCTAssertNil(dismissed.superview, file: file, line: line)
        XCTAssertTrue(shown.superview === stage, file: file, line: line)
    }
}
