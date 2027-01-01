import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class LayerScrollPhysicsTests: VisibleWindowTestCase {
    private let frame = 1.0 / 120
    private var clock = 1000.0

    override func setUp() { super.setUp(); clock = 1000 }

    private func makeSurface(rows: Int = 300, height: CGFloat = 400, modifier: String = "") throws -> (LoomView, NSWindow, Element) {
        let source = """
        ScrollView {
            VStack(spacing: 0) {
                for i in range(\(rows)) { Text("Row \\(i)").frame(height: 40).fillWidth() }
            }
        }\(modifier)
        """
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: height))
        let view = try loomView(source, width: 300, height: height)
        view.hostedViewsFollowScroll = true
        window.contentView = view
        view.updateNow()
        view.layerScrollMotion.now = { [unowned self] in self.clock }
        let scroll = try XCTUnwrap(view.firstScroll())
        _ = try XCTUnwrap(view.scrollContentLayers(of: scroll).first)
        return (view, window, scroll)
    }

    private func make(rows: Int = 300, height: CGFloat = 400, modifier: String = "") throws -> (LoomView, NSWindow, Element, ScrollLayer) {
        let (view, window, scroll) = try makeSurface(rows: rows, height: height, modifier: modifier)
        return (view, window, scroll, try XCTUnwrap(scroll.renderObject as? ScrollLayer))
    }

    private func send(_ view: LoomView, _ dy: CGFloat, dx: CGFloat = 0, phase: Int64 = 0, momentum: Int64 = 0, scrollCount: Int64 = 0) throws {
        let e = try event(dy, dx: dx, phase: phase, momentum: momentum, scrollCount: scrollCount, at: clock)
        XCTAssertEqual(e.momentumPhase.rawValue, UInt(momentum == 3 ? 8 : momentum == 2 ? 4 : momentum == 1 ? 1 : 0))
        view.scrollWheel(with: e, at: CGPoint(x: 100, y: 100))
    }

    private func advance(_ view: LoomView, frames: Int = 1) {
        for _ in 0..<frames {
            clock += frame
            view.layerScrollMotion.tick(frame)
        }
    }

    private func stretch(_ view: LoomView, _ scroll: Element) {
        for _ in 0..<400 where scroll.scrollOffset.y <= scroll.maxScrollOffset { advance(view) }
        advance(view, frames: 6)
    }

    private func flick(_ view: LoomView, speed: CGFloat, events: Int = 10, restBeforeLift: Double = 0, scrollCount: Int64 = 0) throws {
        try send(view, 0, phase: 128)
        clock += frame
        let step = -speed * CGFloat(frame)
        try send(view, step, phase: 1, scrollCount: scrollCount)
        view.layerScrollMotion.tick(frame)
        for _ in 1..<events {
            clock += frame
            try send(view, step, phase: 2, scrollCount: scrollCount)
            view.layerScrollMotion.tick(frame)
        }
        clock += frame + restBeforeLift
        try send(view, 0, phase: 4, scrollCount: scrollCount)
    }

    private struct Recording: Decodable {
        let origin, velocity, durationUntilStop, destinationOrigin: Double
        let positions: [Double]
    }

    private func recordings(_ group: String) throws -> [Recording] {
        let tests = URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent()
        let data = try Data(contentsOf: tests.appendingPathComponent("Fixtures/swift-glide.json"))
        return try XCTUnwrap(JSONDecoder().decode([String: [Recording]].self, from: data)[group])
    }

    func testAFlickGlidesOnTheRenderServerWithAppKitsMomentum() throws {
        let (view, _, scroll, layer) = try make()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        XCTAssertTrue((motion.gliding != nil), "the release starts Loom's own deceleration")
        XCTAssertNotNil(layer.content.animation(forKey: LoomLayerScrolling.glideKey), "the deceleration is one Core Animation animation")
        let plan = try XCTUnwrap(motion.freeGlide)
        let seed = try XCTUnwrap(motion.releaseVelocity)
        XCTAssertEqual(seed, 3000, accuracy: 1, "the release velocity is the filtered drag velocity, with no threshold or boost")
        let model = try XCTUnwrap(recordings("free").first)
        XCTAssertEqual(plan.anchor, model.origin)
        XCTAssertEqual(seed, model.velocity, accuracy: 1)
        XCTAssertEqual(plan.rest, model.destinationOrigin, accuracy: 1e-9)
        XCTAssertEqual(model.destinationOrigin - plan.anchor, 1000 * pow(3000.0 / 4000, 4.0 / 3), accuracy: 1, "AppKit's quartic travel of a 3000 pt/s release")
        var offsets: [CGFloat] = [scroll.scrollOffset.y]
        for _ in 0..<400 {
            advance(view)
            offsets.append(scroll.scrollOffset.y)
            if !(motion.gliding != nil) { break }
        }
        for _ in 0..<60 { advance(view) }
        XCTAssertFalse((motion.gliding != nil))
        XCTAssertNil(layer.content.animation(forKey: LoomLayerScrolling.glideKey))
        XCTAssertEqual(Double(scroll.scrollOffset.y), plan.rest)
        let steps = zip(offsets, offsets.dropFirst()).map { $1 - $0 }
        XCTAssertFalse(steps.contains { $0 < 0 }, "no frame moves against the fling")
    }

    func testAGlideRendersAScrollInsidePlainStacksWhereAFullRenderPutsIt() throws {
        let source = try Self.fixture("history-scroll-stack")
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 400))
        defer { window.close() }
        let view = try loomView(source, width: 300, height: 400)
        view.hostedViewsFollowScroll = true
        window.contentView = view
        view.updateNow()
        view.layerScrollMotion.now = { [unowned self] in self.clock }
        let scroll = try XCTUnwrap(view.firstScroll())
        let layer = try XCTUnwrap(scroll.renderObject as? ScrollLayer)
        view.scroll(scroll, toOffset: 2000, animated: false)
        try flick(view, speed: 6000)
        XCTAssertTrue((view.layerScrollMotion.gliding != nil))
        for _ in 0..<120 { advance(view) }
        func rows() -> [Int: CGRect] {
            guard let list = view.runtime.lazyForEaches.first else { return [:] }
            var frames: [Int: CGRect] = [:]
            for row in list.children {
                guard let i = row.locals.last?.asInt else { continue }
                for c in row.layoutChildren {
                    if let l = c.renderObject as? CALayer, l.superlayer != nil { frames[i] = l.frame }
                }
            }
            return frames
        }
        let top = scroll.scrollOffset.y
        let placed = layer.frame
        let glided = rows()
        view.runtime.invalidateAllLayout()
        view.updateNow()
        XCTAssertEqual(scroll.scrollOffset.y, top)
        XCTAssertEqual(layer.frame, placed, "the scroll stays where a full render puts it")
        var compared = 0
        for (i, f) in rows() where f.maxY > top && f.minY < top + 400 {
            XCTAssertEqual(glided[i], f, "visible row \(i) layer")
            compared += 1
        }
        XCTAssertGreaterThan(compared, 0)
    }

    func testSystemMomentumDeltasNeverMoveTheContent() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        let plan = try XCTUnwrap(motion.freeGlide)
        try send(view, 0, momentum: 1)
        for _ in 0..<20 {
            try send(view, -40, momentum: 2)
            advance(view)
            XCTAssertEqual(scroll.scrollOffset.y, plan.offset(at: clock), "the glide alone decides where the content is")
        }
        XCTAssertTrue((motion.gliding != nil))
    }

    func testTheSystemMomentumEndFreezesTheGlideWhereItIsShown() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        let plan = try XCTUnwrap(motion.freeGlide)
        try send(view, 0, momentum: 1)
        advance(view, frames: 20)
        XCTAssertTrue((motion.gliding != nil))
        clock += 0.002
        let shown = plan.offset(at: clock)
        try send(view, 0, momentum: 3)
        XCTAssertFalse((motion.gliding != nil), "a plain flick's system momentum ends before AppKit's glide does, and the glide stops with it")
        XCTAssertEqual(scroll.scrollOffset.y, shown, accuracy: 12)
        let stopped = scroll.scrollOffset.y
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, stopped)
        XCTAssertNil(view.scrollContentLayers(of: scroll).first { $0.animation(forKey: LoomLayerScrolling.glideKey) != nil })
    }

    func testTheSystemMomentumEndOfAnAcceleratedScrollNeedsSeventyPointsPerSecond() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000, scrollCount: 3)
        XCTAssertTrue((motion.gliding != nil))
        try send(view, 0, momentum: 1)
        advance(view, frames: 40)
        XCTAssertTrue((motion.gliding != nil))
        try send(view, 0, momentum: 3)
        XCTAssertTrue((motion.gliding != nil), "the averaged momentum velocity is below 70 pt/s, so an accelerated scroll's system end does not cut the glide")
    }

    func testTheSystemMomentumEndAveragesTheMomentumDeltasOfTheGlide() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000, scrollCount: 3)
        XCTAssertTrue((motion.gliding != nil))
        try send(view, -20, momentum: 1)
        for _ in 0..<40 {
            advance(view)
            try send(view, -20, momentum: 2)
        }
        advance(view)
        XCTAssertTrue((motion.gliding != nil))
        try send(view, 0, momentum: 3)
        XCTAssertFalse((motion.gliding != nil), "the momentum deltas keep the averaged velocity at 2400 pt/s, above the 70 pt/s an accelerated scroll needs, although the finger left 0.35 s ago")
    }

    func testADragPastTheEdgeSwitchesToTheUnacceleratedDeltaOnceStretched() throws {
        XCTAssertEqual(try event(10, phase: 2, scrollCount: 50, at: clock).scrollingDeltaY, 15, "a scroll count of 50 accelerates the 10 pt point delta by half")
        func stretch(_ dy: CGFloat, scrollCount: Int64) throws -> CGFloat {
            let (view, _, scroll) = try makeSurface()
            try send(view, 0, phase: 128)
            clock += frame
            try send(view, dy, phase: 1, scrollCount: scrollCount)
            view.layerScrollMotion.tick(frame)
            for _ in 0..<30 {
                clock += frame
                try send(view, dy, phase: 2, scrollCount: scrollCount)
                view.layerScrollMotion.tick(frame)
            }
            return scroll.scrollOffset.y
        }
        let shown = try stretch(10, scrollCount: 50)
        XCTAssertLessThan(shown, -10)
        XCTAssertGreaterThan(shown, try stretch(15, scrollCount: 0) + 1, "the accelerated delta would stretch further")
    }

    func testTheSystemMomentumEndLeavesAStretchedGlideAlone() throws {
        let (view, _, scroll) = try makeSurface()
        let maxY = scroll.maxScrollOffset
        view.scroll(scroll, toOffset: maxY - 400, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        stretch(view, scroll)
        XCTAssertGreaterThan(scroll.scrollOffset.y, maxY)
        try send(view, 0, momentum: 3)
        XCTAssertTrue((motion.gliding != nil), "a stretched view ignores the system momentum end")
    }

    func testATouchCatchesTheGlideWhereItIsShown() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3600)
        advance(view, frames: 30)
        XCTAssertTrue((motion.gliding != nil))
        clock += 0.002
        let shown = try XCTUnwrap(motion.freeGlide).offset(at: clock)
        try send(view, 0, phase: 128)
        XCTAssertFalse((motion.gliding != nil), "a finger on the trackpad stops the glide")
        XCTAssertEqual(scroll.scrollOffset.y, shown, accuracy: 12, "it stops where the content is")
        let stopped = scroll.scrollOffset.y
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, stopped, "and stays there")
    }

    func testATouchThatLiftsWithoutScrollingLeavesTheCaughtGlideStill() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3600)
        try send(view, -30, momentum: 1)
        for _ in 0..<20 {
            advance(view)
            try send(view, -30, momentum: 2)
        }
        XCTAssertTrue((motion.gliding != nil))
        clock += 0.002
        try send(view, 0, phase: 128)
        XCTAssertFalse((motion.gliding != nil))
        let caught = scroll.scrollOffset.y
        advance(view, frames: 3)
        try send(view, 0, phase: 8)
        XCTAssertFalse((motion.gliding != nil), "AppKit drops the caught velocity and the momentum deltas on the touch, so lifting the fingers does not fling again")
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, caught)
        XCTAssertNil(view.scrollContentLayers(of: scroll).first { $0.animation(forKey: LoomLayerScrolling.glideKey) != nil })
    }

    func testRestingBeforeTheLiftReleasesWithoutAGlide() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        try flick(view, speed: 3000, restBeforeLift: 0.25)
        let lifted = scroll.scrollOffset.y
        XCTAssertFalse((view.layerScrollMotion.gliding != nil), "an ended event 0.2 s after the last delta releases at zero velocity")
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, lifted)
    }

    func testAShortRestBeforeTheLiftStillFlings() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        try flick(view, speed: 3000, restBeforeLift: 0.1)
        XCTAssertTrue((view.layerScrollMotion.gliding != nil), "AppKit has no resting timeout shorter than 0.2 s")
    }

    func testAFlickIntoTheBottomBouncesOnTheElasticCurve() throws {
        let (view, _, scroll) = try makeSurface()
        let maxY = scroll.maxScrollOffset
        view.scroll(scroll, toOffset: maxY - 400, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        var peak: CGFloat = 0
        for _ in 0..<400 {
            advance(view)
            peak = max(peak, scroll.scrollOffset.y - maxY)
        }
        XCTAssertGreaterThan(peak, 5, "the content stretches past the end")
        XCTAssertEqual(scroll.scrollOffset.y, maxY)
        XCTAssertFalse((motion.gliding != nil))
    }

    func testAPullPastTheTopSpringsBackOnTheRenderServer() throws {
        let (view, _, scroll, layer) = try make()
        let motion = view.layerScrollMotion
        try send(view, 0, phase: 128)
        clock += frame
        try send(view, 5, phase: 1)
        advance(view)
        for _ in 0..<39 {
            try send(view, 5, phase: 2)
            advance(view)
        }
        clock += 0.3
        let pulled = scroll.scrollOffset.y
        XCTAssertEqual(pulled, -floor(400 * (1 - 1 / (1 + 0.075 * 200 / 400))), "AppKit's whole-point hyperbolic stretch of a 200 pt pull")
        try send(view, 0, phase: 4)
        XCTAssertTrue((motion.gliding != nil), "the return is a render-server animation")
        XCTAssertNotNil(layer.content.animation(forKey: LoomLayerScrolling.glideKey))
        XCTAssertEqual(motion.path[1], Double(pulled))
        XCTAssertEqual(motion.releaseVelocity, 0)
        for _ in 0..<200 {
            advance(view)
            guard (motion.gliding != nil) else { break }
        }
        for _ in 0..<60 { advance(view) }
        XCTAssertEqual(scroll.scrollOffset.y, 0)
    }

    func testFlicksInARowTravelTheSameDistance() throws {
        let (view, _, scroll) = try makeSurface(rows: 3000)
        view.scroll(scroll, toOffset: 1000, animated: false)
        let motion = view.layerScrollMotion
        var distances: [CGFloat] = []
        for _ in 0..<4 {
            try flick(view, speed: 3000, events: 12)
            let plan = try XCTUnwrap(motion.freeGlide)
            distances.append(CGFloat(plan.rest - plan.anchor))
            advance(view, frames: 20)
        }
        for d in distances.dropFirst() { XCTAssertEqual(d, distances[0], accuracy: 1, "AppKit has no streak multiplier") }
    }

    func testAProgrammaticScrollOrAWheelStopsTheGlide() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        advance(view, frames: 10)
        view.scroll(scroll, toOffset: 500, animated: false)
        XCTAssertFalse((motion.gliding != nil))
        XCTAssertNil(view.scrollContentLayers(of: scroll).first { $0.animation(forKey: LoomLayerScrolling.glideKey) != nil })
        XCTAssertEqual(scroll.scrollOffset.y, 500)

        try flick(view, speed: 3000)
        advance(view, frames: 10)
        XCTAssertTrue((motion.gliding != nil))
        view.scrollWheel(with: wheel(dy: -1, lines: true), at: CGPoint(x: 100, y: 100))
        XCTAssertFalse((motion.gliding != nil), "a mouse wheel notch takes over")
    }

    func testALiftAndAWheelNotchStartTheirGlidesAtTheScreensRateOnTheLiveClock() throws {
        let (view, _, scroll) = try makeSurface()
        let motion = view.layerScrollMotion, point = CGPoint(x: 100, y: 100)
        motion.now = nil
        var time = LoomHostClock.now - 12 * frame
        func drag(_ dy: CGFloat, _ phase: Int64) throws {
            view.scrollWheel(with: try event(dy, phase: phase, at: time), at: point)
            motion.tick(frame)
            time += frame
        }
        func period() -> Double? {
            motion.isOnCourse && motion.path.count == 12 ? motion.path[11] : nil
        }
        let expected = 1 / Double(view.screenRate ?? LoomView.mainScreenRate)
        try drag(0, 128)
        try drag(40, 1)
        for _ in 0 ..< 8 { try drag(40, 2) }
        try drag(0, 4)
        XCTAssertLessThan(scroll.scrollOffset.y, 0)
        XCTAssertEqual(period(), expected, "the lift")
        view.scrollWheel(with: wheel(dy: -1, lines: true), at: point)
        XCTAssertEqual(period(), expected, "the rebound after the notch")
    }

    func testAGlideFrozenByTheHostEndsTheLiveScroll() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        var live: [Bool] = []
        view.addLiveScrollObserver { _, started in live.append(started) }
        try flick(view, speed: 3000)
        advance(view, frames: 10)
        XCTAssertTrue((motion.gliding != nil))
        XCTAssertEqual(live, [true])
        view.scrollByUser(scroll, by: 0)
        XCTAssertFalse(view.isGliding(scroll), "the host froze the content where it was shown")
        advance(view, frames: 2)
        XCTAssertFalse((motion.gliding != nil))
        XCTAssertFalse(LoomView.glideActive)
        XCTAssertEqual(live, [true, false], "the gesture is over, so the live scroll ends; a history that stays in its tracking state places every later message without motion")
    }

    func testAProgrammaticScrollDuringTheBounceEndsTheGlideAtTheTarget() throws {
        let (view, _, scroll) = try makeSurface()
        let maxY = scroll.maxScrollOffset
        view.scroll(scroll, toOffset: maxY - 400, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        stretch(view, scroll)
        XCTAssertGreaterThan(scroll.scrollOffset.y, maxY)
        view.scroll(scroll, toOffset: 500, animated: false)
        XCTAssertFalse((motion.gliding != nil))
        XCTAssertNil(view.scrollContentLayers(of: scroll).first { $0.animation(forKey: LoomLayerScrolling.glideKey) != nil })
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, 500)
    }

    func testEveryMoveOfTheHostsOwnStopsAGlideAtOnce() throws {
        let pageDown = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil, characters: "\u{F72D}", charactersIgnoringModifiers: "\u{F72D}", isARepeat: true, keyCode: 121))
        let moves: [(String, (LoomView, Element) -> Void)] = [
            ("scroll", { $0.scroll($1, toOffset: 100, animated: false) }),
            ("user", { $0.scrollByUser($1, by: -50) }),
            ("bar", { view, _ in XCTAssertTrue(view.pressPageBar(event(view, .leftMouseDown, CGPoint(x: 295, y: 50)), at: CGPoint(x: 295, y: 50))); view.updateNow() }),
            ("keys", { view, _ in XCTAssertTrue(view.layerScrollMotion.keyDown(pageDown)) }),
            ("autoscroll", { view, scroll in
                view.autoscroll(scroll, with: event(view, .leftMouseDragged, CGPoint(x: 100, y: 440)))
                LoomDragScroll.timer = nil
            }),
        ]
        for (name, move) in moves {
            let (view, _, scroll) = try makeSurface()
            view.scroll(scroll, toOffset: 3000, animated: false)
            try flick(view, speed: 3000)
            advance(view, frames: 5)
            XCTAssertTrue(view.isGliding(scroll), name)
            let before = scroll.scrollOffset.y
            move(view, scroll)
            XCTAssertFalse(view.isGliding(scroll), name)
            let offset = scroll.scrollOffset.y
            XCTAssertNotEqual(offset, before, name)
            advance(view, frames: 30)
            XCTAssertEqual(scroll.scrollOffset.y, offset, name)
        }
    }

    func testAMoveToTheEdgeAGlideIsStretchedPastStopsIt() throws {
        let (view, _, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 300, animated: false)
        try flick(view, speed: -3000)
        for _ in 0..<120 where scroll.scrollOffset.y > -5 { advance(view) }
        XCTAssertLessThan(scroll.scrollOffset.y, 0)
        XCTAssertTrue(view.isGliding(scroll))
        view.scrollByUser(scroll, by: -10)
        XCTAssertFalse(view.isGliding(scroll))
        XCTAssertEqual(scroll.scrollOffset.y, 0)
        for _ in 0..<60 {
            advance(view)
            XCTAssertEqual(scroll.scrollOffset.y, 0)
        }
    }

    func testARowNavigationStopsAGlideStretchedPastTheOtherEdge() throws {
        let (view, _, scroll) = try makeSurface(modifier: ".id(\"list\")")
        view.scroll(scroll, toOffset: 300, animated: false)
        try flick(view, speed: -3000)
        for _ in 0..<120 where scroll.scrollOffset.y > -5 { advance(view) }
        XCTAssertLessThan(scroll.scrollOffset.y, 0)
        XCTAssertTrue(view.isGliding(scroll))
        XCTAssertTrue(view.runtime.pageSession?.handle?.observe([.string("scrollEnqueue"), .string("list"), .int(2), .string(""), .double(1000), .bool(false), .double(.nan), .bool(true)]) != nil)
        view.runtime.pageSession?.pendingScroll = true
        view.updateNow()
        XCTAssertFalse(view.isGliding(scroll))
        XCTAssertEqual(scroll.scrollOffset.y, 1000)
        for _ in 0..<30 {
            advance(view)
            XCTAssertEqual(scroll.scrollOffset.y, 1000)
        }
    }

    func testContentShiftedUnderTheGlideCarriesItsDestination() throws {
        let (view, _, scroll) = try makeSurface(rows: 600)
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try flick(view, speed: 3000)
        advance(view, frames: 10)
        let before = CGFloat(try XCTUnwrap(motion.freeGlide).rest)
        scroll.settleScroll(at: scroll.scrollOffset.y + 400)
        view.applyScroll(scroll)
        advance(view)
        let after = CGFloat(try XCTUnwrap(motion.freeGlide).rest)
        XCTAssertEqual(after - before, 400, accuracy: 0.5)
        for _ in 0..<400 { advance(view) }
        XCTAssertEqual(scroll.scrollOffset.y, after, accuracy: 0.5)
    }

    func testAnInelasticEdgeStopsTheDragAndTheFling() throws {
        let (view, _, scroll) = try makeSurface(modifier: ".elastic(\"none\")")
        let motion = view.layerScrollMotion
        try send(view, 0, phase: 128)
        clock += frame
        try send(view, 20, phase: 1)
        for _ in 0..<10 {
            clock += frame
            try send(view, 20, phase: 2)
            view.layerScrollMotion.tick(frame)
        }
        XCTAssertEqual(scroll.scrollOffset.y, 0, "a stiff top edge does not stretch")
        clock += frame
        try send(view, 0, phase: 4)
        XCTAssertFalse((motion.gliding != nil))
        XCTAssertEqual(scroll.scrollOffset.y, 0)
    }

    func testTheTouchStateFollowsTheFingersNotTheMotion() throws {
        let (view, window, scroll) = try makeSurface()
        view.scroll(scroll, toOffset: 2000, animated: false)
        XCTAssertFalse(view.isScrollTouched(scroll))
        try send(view, 0, phase: 128)
        XCTAssertTrue(view.isScrollTouched(scroll), "fingers resting on the trackpad touch the scroll before it moves")
        clock += frame
        try send(view, -20, phase: 1)
        for _ in 0..<5 {
            clock += frame
            try send(view, -20, phase: 2)
            advance(view)
        }
        advance(view, frames: 60)
        XCTAssertTrue(view.isScrollTouched(scroll), "a paused drag still holds the scroll")
        clock += frame
        try send(view, 0, phase: 4)
        XCTAssertFalse(view.isScrollTouched(scroll), "the lift releases it, even while the glide runs")
        advance(view, frames: 400)
        try send(view, 0, phase: 128)
        XCTAssertTrue(view.isScrollTouched(scroll))
        try send(view, 0, phase: 8)
        XCTAssertFalse(view.isScrollTouched(scroll), "fingers that lift without scrolling cancel the touch")
        try send(view, 0, phase: 128)
        view.scrollWheel(with: wheel(dy: -1, lines: true), at: CGPoint(x: 100, y: 100))
        XCTAssertFalse(view.isScrollTouched(scroll), "a mouse wheel notch means no fingers are on a trackpad gesture")
        try send(view, 0, phase: 128)
        XCTAssertTrue(view.isScrollTouched(scroll))
        try send(view, 0, momentum: 3)
        XCTAssertTrue(view.isScrollTouched(scroll), "the end of an earlier momentum stream does not lift the new touch")
        view.revealScrollStarted()
        XCTAssertFalse(view.isScrollTouched(scroll), "a swipe that takes the gesture over drops the touch")
        clock += frame
        try send(view, -20, phase: 2)
        XCTAssertFalse(view.isScrollTouched(scroll))
        try send(view, 0, phase: 128)
        XCTAssertTrue(view.isScrollTouched(scroll))
        window.contentView = nil
        XCTAssertFalse(view.isScrollTouched(scroll), "a view that leaves its window drops the touch")
    }

    func testAContentShiftUnderTheFingersNeitherFeedsTheReleaseVelocityNorMovesTheGlideStart() throws {
        func release(shift: CGFloat) throws -> (velocity: CGFloat, anchor: CGFloat, first: CGFloat, rest: CGFloat) {
            clock = 1000
            let (view, _, scroll) = try makeSurface(rows: 3000)
            view.scroll(scroll, toOffset: 2000, animated: false)
            let step: CGFloat = -3000 * CGFloat(frame)
            try send(view, 0, phase: 128)
            clock += frame
            try send(view, step, phase: 1)
            view.layerScrollMotion.tick(frame)
            for index in 1..<10 {
                if index == 5, shift != 0 {
                    scroll.scrollOffset.y += shift
                    view.updateNow()
                }
                clock += frame
                try send(view, step, phase: 2)
                view.layerScrollMotion.tick(frame)
            }
            clock += frame
            try send(view, 0, phase: 4)
            let plan = try XCTUnwrap(view.layerScrollMotion.freeGlide)
            clock = plan.anchorTime
            view.layerScrollMotion.tick(frame)
            let first = scroll.scrollPosition
            return (CGFloat(plan.velocity), CGFloat(plan.anchor), first, CGFloat(plan.rest))
        }
        let plain = try release(shift: 0)
        let shifted = try release(shift: 9000)
        XCTAssertEqual(shifted.velocity, plain.velocity, accuracy: 0.001, "the release velocity comes from the gesture's own deltas, so a merge that moves the offset under the fingers cannot inflate it")
        XCTAssertEqual(shifted.anchor, plain.anchor + 9000, accuracy: 0.5, "the glide starts where the shifted content is")
        XCTAssertEqual(shifted.first, shifted.anchor, accuracy: 0.5, "the first glide frame shows the release origin, so the glide continues the drag without a step")
        XCTAssertEqual(shifted.rest - shifted.anchor, plain.rest - plain.anchor, accuracy: 0.5)
    }

    private func makeSwipeArea() throws -> (LoomView, NSWindow, Element) {
        let source = """
        ZStack(alignment: .topLeading) {
            ScrollView {
                VStack(spacing: 0) {
                    for i in range(600) { Text("Row \\(i)").frame(height: 40).fillWidth() }
                }
            }
        }.onSwipeDrag(leading: true, trailing: true) { emit("swipe", phase) }
        """
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 400))
        let view = try loomView(source, width: 300, height: 400)
        view.hostedViewsFollowScroll = true
        window.contentView = view
        view.updateNow()
        view.layerScrollMotion.now = { [unowned self] in self.clock }
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, toOffset: 2000, animated: false)
        _ = try XCTUnwrap(view.scrollContentLayers(of: scroll).first)
        return (view, window, scroll)
    }

    private func glideWithSystemMomentum(_ view: LoomView, frames: Int) throws {
        try flick(view, speed: 3600)
        XCTAssertTrue((view.layerScrollMotion.gliding != nil))
        try send(view, -30, momentum: 1)
        for _ in 0..<frames {
            advance(view)
            try send(view, -30, momentum: 2)
        }
    }

    func testFingersThatStopAGlideOverASwipeAreaLeaveTheContentWhereItWasShown() throws {
        let (view, window, scroll) = try makeSwipeArea()
        defer { window.close() }
        let motion = view.layerScrollMotion
        try glideWithSystemMomentum(view, frames: 30)
        XCTAssertTrue((motion.gliding != nil))
        clock += 0.002
        try send(view, 0, momentum: 3)
        XCTAssertFalse((motion.gliding != nil), "the momentum end of the touch freezes the glide")
        let caught = scroll.scrollOffset.y
        try send(view, 0, phase: 128)
        XCTAssertTrue(view.isScrollTouched(scroll), "the swipe area waits for a direction, but the scroll under it is touched")
        advance(view, frames: 3)
        try send(view, 0, phase: 8)
        XCTAssertEqual(scroll.scrollOffset.y, caught, "lifting the fingers leaves the content where the touch caught it, not where the system momentum would have taken it")
        XCTAssertFalse((motion.gliding != nil), "and does not fling again")
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, caught)
    }

    func testALiftWithoutItsTouchDoesNotReplayTheSystemMomentumOfTheGlide() throws {
        let (view, _, scroll) = try makeSurface(rows: 600)
        view.scroll(scroll, toOffset: 2000, animated: false)
        let motion = view.layerScrollMotion
        try glideWithSystemMomentum(view, frames: 30)
        clock += 0.002
        try send(view, 0, momentum: 3)
        XCTAssertFalse((motion.gliding != nil))
        let caught = scroll.scrollOffset.y
        advance(view, frames: 3)
        try send(view, 0, phase: 8)
        XCTAssertEqual(scroll.scrollOffset.y, caught, "a lift whose touch went elsewhere starts its own gesture instead of continuing the finished one")
        XCTAssertFalse((motion.gliding != nil))
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, caught)
        XCTAssertNil(view.scrollContentLayers(of: scroll).first { $0.animation(forKey: LoomLayerScrolling.glideKey) != nil })
    }

    func testATouchOverASwipeAreaStopsTheGlideWhereItIsShown() throws {
        let (view, window, scroll) = try makeSwipeArea()
        defer { window.close() }
        let motion = view.layerScrollMotion
        try glideWithSystemMomentum(view, frames: 20)
        XCTAssertTrue((motion.gliding != nil))
        clock += 0.002
        let shown = try XCTUnwrap(motion.freeGlide).offset(at: clock)
        try send(view, 0, phase: 128)
        XCTAssertFalse((motion.gliding != nil), "fingers on a swipe area stop the glide like anywhere else")
        XCTAssertEqual(scroll.scrollOffset.y, shown, accuracy: 12)
        let stopped = scroll.scrollOffset.y
        for _ in 0..<4 {
            advance(view)
            try send(view, -30, momentum: 2)
        }
        try send(view, 0, momentum: 3)
        advance(view, frames: 20)
        XCTAssertEqual(scroll.scrollOffset.y, stopped, "while the fingers rest")
        try send(view, 0, phase: 8)
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, stopped, "and after they lift")
    }

    func testASwipeThatTheSwipeAreaClaimsReleasesTheScrollTouch() throws {
        let (view, window, scroll) = try makeSwipeArea()
        defer { window.close() }
        let before = scroll.scrollOffset.y
        try send(view, 0, phase: 128)
        XCTAssertTrue(view.isScrollTouched(scroll))
        clock += frame
        try send(view, 0, dx: -40, phase: 1)
        XCTAssertFalse(view.isScrollTouched(scroll), "a horizontal swipe belongs to the swipe area, not to the scroll")
        for _ in 0..<5 {
            clock += frame
            try send(view, 0, dx: -40, phase: 2)
        }
        clock += frame
        try send(view, 0, phase: 4)
        XCTAssertFalse(view.isScrollTouched(scroll))
        advance(view, frames: 60)
        XCTAssertEqual(scroll.scrollOffset.y, before)
        XCTAssertFalse((view.layerScrollMotion.gliding != nil))
    }

    func testTheHoverFollowsTheRowsThatGlideUnderAStationaryPointer() throws {
        hold(LoomView.primaryButtonDown, { false }) { LoomView.primaryButtonDown = $0 }
        let view = try rendered("""
        state over = -1
        ScrollView {
            List(spacing: 0) {
                for i in range(300) key i { Rect().frame(height: 40).fillWidth().hoverColor(.accent).onHover { if hovering { over = i } } }
            }
        }
        """, width: 300, height: 400)
        view.layerScrollMotion.now = { [unowned self] in self.clock }
        view.mouseMoved(with: try XCTUnwrap(NSEvent.mouseEvent(with: .mouseMoved, location: view.convert(CGPoint(x: 100, y: 100), to: nil),
            modifierFlags: [], timestamp: 1, windowNumber: 0, context: nil, eventNumber: 1, clickCount: 0, pressure: 0)))
        XCTAssertEqual(view.runtime.value(of: "over"), .int(2))
        #if DEBUG
        let page = try XCTUnwrap(view.rustPage)
        for dy: CGFloat in [-40, -40, 40, 40] {
            let before = page.lentValues
            try send(view, dy)
            advance(view)
            XCTAssertEqual(page.lentValues - before, 0)
        }
        #endif
        try flick(view, speed: 3000)
        XCTAssertTrue((view.layerScrollMotion.gliding != nil))
        let lifted = view.runtime.value(of: "over")
        advance(view, frames: 600)
        XCTAssertFalse((view.layerScrollMotion.gliding != nil))
        let offset = try XCTUnwrap(view.firstScroll()).scrollOffset.y
        XCTAssertNotEqual(view.runtime.value(of: "over"), lifted)
        XCTAssertEqual(view.runtime.value(of: "over"), .int(Int((offset + 100) / 40)))
    }

    private func makeHistory(names: Bool = true, height: CGFloat = 400, underlined: Bool = false, spans: Bool = false) throws -> (LoomView, Element) {
        let markdown = "\"**Post \\(i)** with `code`, *italic* and [a link](https://t.me) in a paragraph that wraps onto several lines\""
        let parts = "spans: [[\"text\": \"Post \\(i)\", \"bold\": true, \"color\": \"#ff0000\"], [\"text\": \" with bold words in a paragraph of several parts that wraps onto several lines\"]]"
        let source = """
        ScrollView {
            List(spacing: 8) {
                for i in range(400) key i {
                    VStack(spacing: 4, alignment: .leading) {
                        \(names ? "Text(\"Sender \\(i)\").font(size: 13)" : "")
                        Text(\(spans ? parts : markdown)).markdown(.rich).font(size: 14)\(underlined ? ".underline()" : "").fillWidth()
                    }.padding(8).fillWidth()
                }
            }
        }
        """
        let view = try loomView(source, width: 300, height: height, trust: .app)
        view.hostedViewsFollowScroll = true
        view.preferLayerBackedListRendering()
        view.updateNow()
        view.layerScrollMotion.now = { [unowned self] in self.clock }
        return (view, try XCTUnwrap(view.firstScroll()))
    }

    func testAGlideFindsTheTextOfTheRowsItCreatesAlreadyShaped() throws {
        let (view, _) = try makeHistory()
        try flick(view, speed: 12000)
        let warmed = view.textSystem.warmed
        var shaped = 0
        for _ in 0..<240 where (view.layerScrollMotion.gliding != nil) {
            let before = view.textSystem.mainLayouts
            advance(view)
            shaped += view.textSystem.mainLayouts - before
        }
        XCTAssertGreaterThan(view.textSystem.warmed, warmed, "the glide went beyond the rows that were shaped before it")
        XCTAssertEqual(shaped, 0, "a glide shaped the text of a new row on the main thread")
    }

    func testAGlideBackOverShapedRowsShapesNothingAgain() throws {
        let (view, _) = try makeHistory()
        try flick(view, speed: 12000)
        for _ in 0..<900 where (view.layerScrollMotion.gliding != nil) { advance(view) }
        let warmed = view.textSystem.warmed, shaped = view.textSystem.mainLayouts
        try flick(view, speed: -6000)
        for _ in 0..<900 where (view.layerScrollMotion.gliding != nil) { advance(view) }
        XCTAssertEqual(view.textSystem.warmed, warmed)
        XCTAssertEqual(view.textSystem.mainLayouts, shaped)
    }

    private func runMainQueue() {
        var done = false
        DispatchQueue.main.async { done = true }
        while !done { CFRunLoopRunInMode(.defaultMode, 0.01, true) }
    }

    private func drawAhead(_ view: LoomView) {
        for _ in 0..<3 {
            view.waitForBackgroundWork()
            runMainQueue()
        }
    }

    private func longTexts(_ view: LoomView) -> [TextLayer] {
        var found: [TextLayer] = []
        view.runtime.root.forEachDescendant { if let text = $0.renderObject as? TextLayer, text.superlayer != nil, let box = text.box, !TextLayer.storable(box) { found.append(text) } }
        return found
    }

    private func assertPictures(_ view: LoomView, _ label: String, line: UInt = #line) throws {
        let texts = longTexts(view)
        XCTAssertGreaterThan(texts.count, 2, label, line: line)
        for text in texts {
            let box = try XCTUnwrap(text.box), key = try XCTUnwrap(text.renderedKey)
            XCTAssertEqual(key.box, box.serial, label, line: line)
            XCTAssertEqual(key.ink, box.inkVersion, label, line: line)
            XCTAssertEqual(key.color, text.color, label, line: line)
            let plan = TextRasterizer.plan(box, color: text.color, size: text.bounds.size, scale: text.contentsScale, inset: text.inset, align: text.align, space: text.rasterSpace)
            let expected = try XCTUnwrap(TextRasterizer.raster(plan, box: box, color: text.color, scale: text.contentsScale))
            XCTAssertEqual((text.image as! CGImage).dataProvider?.data as Data?, expected.dataProvider?.data as Data?, label, line: line)
        }
    }

    private func rowsOfTheGlide(_ view: LoomView, _ list: Element, delay: Int = 1, each: () -> Void = {}) -> (created: Int, drawn: Int) {
        var created = 0, drawn = 0, frame = 0
        while (view.layerScrollMotion.gliding != nil) {
            if frame % delay == 0 { drawAhead(view) }
            frame += 1
            let rows = Set(list.children.map(ObjectIdentifier.init)), before = TextRasterizer.shared.rendered
            advance(view)
            each()
            let new = list.children.filter { !rows.contains(ObjectIdentifier($0)) }.count
            guard new > 0 else { continue }
            created += new
            drawn += TextRasterizer.shared.rendered - before
        }
        return (created, drawn)
    }

    func testAGlideFindsThePicturesOfTheRowsItCreates() throws {
        for (speed, delay, missed) in [(12000, 1, 0.25), (-12000, 1, 0.25), (30000, 3, 0.75)] as [(CGFloat, Int, Double)] {
            TextRasterizer.shared.purge()
            let (view, scroll) = try makeHistory(names: false, height: 800)
            let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
            if speed < 0 { view.scroll(scroll, toOffset: scroll.maxScrollOffset, animated: false) }
            try flick(view, speed: speed)
            let (created, drawn) = rowsOfTheGlide(view, list, delay: delay)
            XCTAssertGreaterThan(created, 16, "\(speed) \(delay)")
            XCTAssertLessThan(Double(drawn), Double(created) * missed, "\(speed) \(delay)")
            try assertPictures(view, "\(speed) \(delay)")
        }
    }

    func testAGlideFindsThePicturesOfTextsMadeOfSpans() throws {
        for speed: CGFloat in [12000, -12000] {
            TextRasterizer.shared.purge()
            let (view, scroll) = try makeHistory(names: false, height: 800, spans: true)
            let list = try XCTUnwrap(view.runtime.lazyForEaches.first)
            if speed < 0 { view.scroll(scroll, toOffset: scroll.maxScrollOffset, animated: false) }
            drawAhead(view)
            try flick(view, speed: speed)
            let layouts = view.textSystem.mainLayouts
            let (created, drawn) = rowsOfTheGlide(view, list)
            XCTAssertGreaterThan(created, 16, "\(speed)")
            XCTAssertLessThan(Double(drawn), Double(created) * 0.25, "\(speed)")
            XCTAssertLessThan(Double(view.textSystem.mainLayouts - layouts), Double(created) * 0.25, "\(speed)")
            try assertPictures(view, "\(speed)")
        }
    }

    private func pictures(_ row: String, before: String = "", after: String = "", speed: CGFloat, change: (LoomView) -> Void = { _ in }) throws -> (created: Int, drawn: Int, ahead: Int, unused: Int, shaped: Int) {
        TextRasterizer.shared.purge()
        let view = LoomView(document: try LoomCompiler.compile("\(before)\nScrollView { List(spacing: 8) { for i in range(400) key i { VStack(alignment: .leading) { \(row) }.padding(8).fillWidth() } } }\(after)", trust: .app), frame: NSRect(x: 0, y: 0, width: 300, height: 800), trust: .app)
        view.hostedViewsFollowScroll = true
        view.preferLayerBackedListRendering()
        view.updateNow()
        view.layerScrollMotion.now = { [unowned self] in self.clock }
        let scroll = try XCTUnwrap(view.firstScroll()), list = try XCTUnwrap(view.runtime.lazyForEaches.first)
        if speed < 0 { view.scroll(scroll, toOffset: scroll.maxScrollOffset, animated: false) }
        change(view)
        view.updateNow()
        drawAhead(view)
        let start = TextRasterizer.shared.rendered, layouts = view.textSystem.mainLayouts
        var shown = Set(longTexts(view).compactMap(\.renderedKey))
        let known = shown.count
        try flick(view, speed: speed)
        let (created, drawn) = rowsOfTheGlide(view, list) { shown.formUnion(self.longTexts(view).compactMap(\.renderedKey)) }
        let rendered = TextRasterizer.shared.rendered - start
        return (created, drawn, rendered - drawn, rendered - (shown.count - known), view.textSystem.mainLayouts - layouts)
    }

    private let paragraph = "Text(\"**Post \\(i)** with `code`, *italic* and [a link](https://t.me) in a paragraph that wraps onto several lines\").markdown(.rich).font(size: 14)"

    func testAGlideDrawsEachTextInTheColorOfItsRow() throws {
        let spans = "Text(spans: [[\"text\": \"Post \\(i)\", \"bold\": true, \"color\": \"#ff0000\"], [\"text\": \" in a paragraph of several parts that wraps onto several lines\"]]).font(size: 14)"
        let color = "color(i % 3 == 0 ? \"#ffffff\" : \"#203040\")", some = "color(i % 4 == 0 ? \"#ff0000\" : null)"
        let cases: [(row: String, before: String, after: String)] = [
            ("\(paragraph).\(color).fillWidth()", "", ""),
            ("\(spans).\(color).fillWidth()", "", ""),
            ("\(paragraph).\(some).fillWidth()", "", ".color(\"#203040\")"),
            ("\(spans).\(some).fillWidth()", "state on = true", ".color(on ? \"#203040\" : \"#ffffff\")"),
            ("VStack { \(paragraph).\(some).fillWidth() }.\(color).fillWidth()", "", ""),
            ("VStack { \(paragraph).color(null).fillWidth() }.\(color).fillWidth()", "", ""),
            ("VStack { \(paragraph).color(tint).fillWidth() }.\(color).fillWidth()", "state tint = null", ""),
            ("VStack { \(paragraph).color(tint).fillWidth() }.\(color).fillWidth()", "state tint = \"#ff0000\"", ""),
            ("VStack { \(paragraph).color(\"#ff0000\").fillWidth() }.\(color).fillWidth()", "", ""),
            ("\(paragraph).color(i % 4 == 1 ? \"#ff0000\" : null).fillWidth()", "", ""),
            ("Card(out: i % 3 == 0) { \(paragraph).fillWidth() }", "component Card(out) { VStack { content }.color(out ? \"#ffffff\" : \"#203040\").fillWidth() }", "")]
        for (row, before, after) in cases {
            for speed: CGFloat in [12000, -12000] {
                let glide = try pictures(row, before: before, after: after, speed: speed), label = "\(row) \(after) \(speed)"
                XCTAssertGreaterThan(glide.created, 16, label)
                XCTAssertLessThan(Double(glide.drawn), Double(glide.created) * 0.25, label)
                XCTAssertLessThan(Double(glide.unused), Double(glide.ahead) * 0.2, label)
                XCTAssertLessThan(glide.shaped, 4, label)
            }
        }
    }

    func testAGlideFollowsAChangeOfTheColorAroundItsList() throws {
        for speed: CGFloat in [12000, -12000] {
            let glide = try pictures("\(paragraph).fillWidth()", before: "state on = true", after: ".color(on ? \"#203040\" : \"#ffffff\")", speed: speed) { $0.runtime.set("on", .bool(false)) }
            XCTAssertGreaterThan(glide.created, 16, "\(speed)")
            XCTAssertLessThan(Double(glide.drawn), Double(glide.created) * 0.25, "\(speed)")
            XCTAssertLessThan(glide.shaped, 4, "\(speed)")
        }
    }

    func testAGlideDrawsNothingAheadForATextThatNeedsNoPicture() throws {
        let row = "Text(spans: [[\"text\": \"Post \\(i) \"], [\"text\": \"\u{1F600}\", \"emoji\": \"42\"], [\"text\": \" with a custom emoji in a paragraph that wraps onto several lines\"]]).font(size: 14).color(.accent).fillWidth()"
        let glide = try pictures(row, speed: 12000)
        XCTAssertGreaterThan(glide.created, 10)
        XCTAssertEqual(glide.ahead, 0)
    }

    func testAGlideDrawsOnlyTheBranchThatARowShows() throws {
        let row = "if i % 3 == 0 { \(paragraph).padding(leading: 4, trailing: 12).fillWidth() } else { \(paragraph).padding(leading: 12, trailing: 4).fillWidth() }"
        let glide = try pictures(row, speed: 12000)
        XCTAssertGreaterThan(glide.ahead, 40)
        XCTAssertLessThan(glide.unused, 4)
    }

    func testAGlideThatItsRowsShiftDrawsTheRowsThatItReaches() throws {
        let row = "\(paragraph).fillWidth(); if i < 300 { Rect().fillWidth().frame(height: 200) }"
        let glide = try pictures(row, speed: -12000)
        XCTAssertGreaterThan(glide.ahead, 20)
        XCTAssertLessThan(glide.unused, 4)
    }

    func testRowsWithoutATextDoNotKeepTheNextTextsFromBeingDrawn() throws {
        let row = "if i < 2 || i >= 44 { \(paragraph).fillWidth() } else { Rect().fillWidth().frame(height: 60) }"
        let glide = try pictures(row, speed: 12000)
        XCTAssertGreaterThan(glide.ahead - glide.unused, 40)
        XCTAssertLessThan(glide.unused, 4)
    }

    func testAPictureDrawnAheadNeverOutlivesItsThemeOrWidth() throws {
        let changes: [(String, (LoomView) -> Void)] = [("theme", { $0.theme = .dark }), ("width", { $0.setFrameSize(NSSize(width: 260, height: 400)) }), ("scale", { $0.renderer.scale = 1 })]
        for (label, change) in changes {
            TextRasterizer.shared.purge()
            let (view, _) = try makeHistory()
            try flick(view, speed: 6000)
            for step in 0..<30 where (view.layerScrollMotion.gliding != nil) {
                if step == 10 {
                    change(view)
                    view.updateNow()
                }
                drawAhead(view)
                advance(view)
            }
            try assertPictures(view, label)
        }
    }

    private func drawnAhead(_ change: (LoomView) -> Void) throws -> Int {
        TextRasterizer.shared.purge()
        let (view, _) = try makeHistory(names: false)
        try flick(view, speed: 6000)
        advance(view, frames: 2)
        TextRasterizer.shared.waitForPending()
        change(view)
        let list = try XCTUnwrap(view.runtime.lazyForEaches.first), rows = list.children.count, drawn = TextRasterizer.shared.rendered
        runMainQueue()
        TextRasterizer.shared.waitForPending()
        runMainQueue()
        return TextRasterizer.shared.rendered - drawn - (list.children.count - rows)
    }

    func testOnlyAGlideThatStillRunsInTheSamePaletteDrawsAhead() throws {
        let running = try drawnAhead { _ in }
        XCTAssertGreaterThan(running, 3)
        XCTAssertLessThan(try drawnAhead { $0.theme = .dark }, running - 2)
        XCTAssertLessThan(try drawnAhead { $0.releaseHeldPositionForNavigation($0.firstScroll()) }, running - 2)
    }

    func testAViewThatGoesAwayWhileItsTextsAreDrawnIsReleased() throws {
        weak var released: LoomView?
        try autoreleasepool {
            let (view, _) = try makeHistory()
            try flick(view, speed: 6000)
            advance(view, frames: 2)
            released = view
        }
        let limit = Date().addingTimeInterval(2)
        while released != nil, Date() < limit { CFRunLoopRunInMode(.defaultMode, 0.01, false) }
        XCTAssertNil(released)
    }

    func testTheSameGlideAgainDrawsOnlyTheTextsThatHaveNoPicture() throws {
        let (view, scroll) = try makeHistory(names: false, height: 800)
        var ahead: [Int] = []
        for purges in [true, true, false] {
            view.scroll(scroll, toOffset: 0, animated: false)
            view.updateNow()
            drawAhead(view)
            if purges { TextRasterizer.shared.purge() }
            try flick(view, speed: 12000, events: 2)
            var drawn = 0
            for _ in 0..<3 {
                advance(view)
                let before = TextRasterizer.shared.rendered
                drawAhead(view)
                drawn += TextRasterizer.shared.rendered - before
            }
            XCTAssertTrue((view.layerScrollMotion.gliding != nil))
            view.releaseHeldPositionForNavigation(view.firstScroll())
            ahead.append(drawn)
        }
        XCTAssertGreaterThan(ahead[0], 8)
        XCTAssertGreaterThan(ahead[1], 8)
        XCTAssertEqual(ahead[2], 0)
    }

    func testAGlideFindsThePicturesOfRowsThatExistButWereNeverDrawn() throws {
        for speed: CGFloat in [12000, -12000] {
            let (view, scroll) = try makeHistory(names: false, height: 800)
            view.scroll(scroll, toOffset: 4000, animated: false)
            drawAhead(view)
            try flick(view, speed: speed)
            for _ in 0..<20 {
                drawAhead(view)
                advance(view)
            }
            TextRasterizer.shared.purge()
            try flick(view, speed: -speed)
            advance(view, frames: 2)
            var shown = 0, drawn = 0
            while (view.layerScrollMotion.gliding != nil) {
                drawAhead(view)
                let layers = longTexts(view).count, before = TextRasterizer.shared.rendered
                advance(view)
                shown += max(0, longTexts(view).count - layers)
                drawn += TextRasterizer.shared.rendered - before
            }
            XCTAssertGreaterThan(shown, 15, "\(speed)")
            XCTAssertLessThan(drawn, 5, "\(speed)")
        }
    }

    private static let photoGrid = """
    state columns = 4
    ScrollView {
        LazyGrid(columns: columns, spacing: 0, rowSpacing: 0) {
            for i in range(4000) key i { Image("peer:\\(i)").frame(width: 100, height: 100) }
        }
    }
    """

    private func makePhotoGrid(_ images: FakeImageSource, _ source: String = photoGrid) throws -> (LoomView, NSWindow, Element) {
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 400, height: 400))
        let view = try loomView(source, width: 400, height: 400, images: images)
        window.contentView = view
        view.updateNow()
        view.layerScrollMotion.now = { [unowned self] in self.clock }
        return (view, window, try XCTUnwrap(view.firstScroll()))
    }

    private func rest(_ view: LoomView) {
        var frames = 0
        while (view.layerScrollMotion.gliding != nil), frames < 400 {
            advance(view)
            RunLoop.main.run(until: Date())
            frames += 1
        }
        XCTAssertFalse((view.layerScrollMotion.gliding != nil))
    }

    private func photoRows(_ images: FakeImageSource) -> Set<Int> { Set(images.loads.compactMap { Int($0.name.dropFirst(5)) }.map { $0 / 4 }) }

    private func shownRows(_ scroll: Element) -> [Int] { Array(Int(scroll.scrollOffset.y / 100)...Int((scroll.scrollOffset.y + 399) / 100)) }

    func testAFastFlingAsksOnlyForThePhotosThatStayInTheWindow() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        try flick(view, speed: 14_000)
        let plan = try XCTUnwrap(view.layerScrollMotion.freeGlide)
        rest(view)
        let end = Int(scroll.scrollOffset.y / 100), asked = photoRows(images)
        let passed = (12..<end).filter { plan.time(reaching: Double($0 * 100 + 100)) - plan.time(reaching: Double($0 * 100 - 400)) < 0.09 }
        XCTAssertGreaterThan(passed.count, 20)
        XCTAssertEqual(passed.filter(asked.contains), [])
        XCTAssertTrue(asked.isSuperset(of: shownRows(scroll)))
        window.contentView = nil
    }

    private func assertNoEmptyPhoto(_ view: LoomView, _ scroll: Element, line: UInt = #line) throws {
        let content = try XCTUnwrap(scroll.renderObject as? ScrollLayer).content, window = CGRect(x: 0, y: scroll.scrollOffset.y, width: 400, height: 400)
        var shown = 0, empty: [String] = []
        view.runtime.root.forEachDescendant {
            guard let photo = $0.renderObject as? ImageLayer, photo.convert(photo.bounds, to: content).intersects(window) else { return }
            shown += 1
            if photo.contents == nil { empty.append($0.style.image) }
        }
        XCTAssertGreaterThanOrEqual(shown, 16, line: line)
        XCTAssertEqual(empty, [], "at \(scroll.scrollOffset.y)", line: line)
    }

    func testAFastFlingShowsEveryPhotoThatIsReady() throws {
        let images = FakeImageSource()
        images.ready = true
        let (view, window, scroll) = try makePhotoGrid(images)
        try flick(view, speed: 14_000)
        while (view.layerScrollMotion.gliding != nil) {
            advance(view)
            try assertNoEmptyPhoto(view, scroll)
        }
        XCTAssertGreaterThan(scroll.scrollOffset.y, 4000)
        XCTAssertTrue(photoRows(images).isSuperset(of: 0...(shownRows(scroll).last ?? 0)))
        window.contentView = nil
    }

    func testAGridThatZoomsInAFastFlingShowsEveryPhotoThatIsReady() throws {
        let images = FakeImageSource()
        images.ready = true
        let (view, window, scroll) = try makePhotoGrid(images, """
        state columns = 4
        ScrollView {
            LazyGrid(columns: columns, spacing: 0, rowSpacing: 0) {
                for i in range(4000) key i { Image("peer:\\(i)").frame(width: 400 / columns, height: 400 / columns) }
            }
        }
        """)
        try flick(view, speed: 14_000)
        for columns in [5, 8, 4] {
            set(view, "columns", .int(columns))
            for _ in 0..<6 {
                advance(view)
                try assertNoEmptyPhoto(view, scroll)
            }
        }
        XCTAssertTrue((view.layerScrollMotion.gliding != nil))
        window.contentView = nil
    }

    func testASlowFlingAsksForEveryPhoto() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        try flick(view, speed: 3000)
        rest(view)
        XCTAssertGreaterThan(scroll.scrollOffset.y, 700)
        XCTAssertTrue(photoRows(images).isSuperset(of: 0...(shownRows(scroll).last ?? 0)))
        window.contentView = nil
    }

    private func waitForPhotos(_ view: LoomView, _ scroll: Element, _ images: FakeImageSource) {
        let deadline = Date(timeIntervalSinceNow: 5)
        while !photoRows(images).isSuperset(of: shownRows(scroll)), Date() < deadline {
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
            advance(view)
        }
        XCTAssertTrue(photoRows(images).isSuperset(of: shownRows(scroll)))
    }

    func testATouchThatStopsAFastFlingAsksForThePhotosInTheWindow() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        try flick(view, speed: 14_000)
        advance(view, frames: 10)
        XCTAssertFalse(photoRows(images).isSuperset(of: shownRows(scroll)))
        try send(view, 0, phase: 128)
        XCTAssertFalse((view.layerScrollMotion.gliding != nil))
        waitForPhotos(view, scroll, images)
        window.contentView = nil
    }

    func testFingersThatHoldAFastListAskForThePhotosInTheWindow() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        try send(view, 0, phase: 128)
        for event in 0..<12 {
            clock += frame
            try send(view, -14_000 * CGFloat(frame), phase: event == 0 ? 1 : 2)
            view.layerScrollMotion.tick(frame)
        }
        XCTAssertFalse((view.layerScrollMotion.gliding != nil))
        XCTAssertFalse(photoRows(images).isSuperset(of: shownRows(scroll)))
        waitForPhotos(view, scroll, images)
        window.contentView = nil
    }

    func testAFastFlingThatTurnsBackHasEveryPhotoWhereItStops() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        try flick(view, speed: 14_000)
        advance(view, frames: 40)
        let turn = scroll.scrollOffset.y
        try flick(view, speed: -8000)
        rest(view)
        XCTAssertLessThan(scroll.scrollOffset.y, turn)
        XCTAssertGreaterThan(scroll.scrollOffset.y, 800)
        XCTAssertTrue(photoRows(images).isSuperset(of: shownRows(scroll)))
        window.contentView = nil
    }

    func testAJumpInAFastFlingAsksForThePhotosWhereItLands() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        try flick(view, speed: 14_000)
        advance(view, frames: 10)
        view.scroll(scroll, by: 40_000)
        XCTAssertGreaterThan(scroll.scrollOffset.y, 40_000)
        rest(view)
        XCTAssertTrue(photoRows(images).isSuperset(of: shownRows(scroll)))
        window.contentView = nil
    }

    func testAGridThatChangesInAFastFlingHasEveryPhotoInTheFrameWhereItStops() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        try flick(view, speed: 14_000)
        advance(view, frames: 10)
        set(view, "columns", .int(2))
        while (view.layerScrollMotion.gliding != nil) { advance(view) }
        let photos = Set(images.loads.map(\.name)), rows = shownRows(scroll)
        XCTAssertTrue(photos.isSuperset(of: ((rows.first ?? 0) * 2...(rows.last ?? 0) * 2 + 1).map { "peer:\($0)" }))
        window.contentView = nil
    }

    func testAPinnedHeaderAsksForItsPhotoWhileTheRowsFlyPast() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images, """
        ScrollView { List { for i in range(4000) key i { Image("peer:\\(i)").frame(width: 400, height: 100).sticky(i == 30) } } }
        """)
        try flick(view, speed: 14_000)
        while scroll.scrollOffset.y < 3400, (view.layerScrollMotion.gliding != nil) { advance(view) }
        let deadline = Date(timeIntervalSinceNow: 5)
        while !images.loads.contains(where: { $0.name == "peer:30" }), Date() < deadline {
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
            advance(view)
        }
        XCTAssertTrue(images.loads.contains { $0.name == "peer:30" })
        XCTAssertFalse(images.loads.contains { $0.name == "peer:\(Int(scroll.scrollOffset.y / 100) + 2)" })
        window.contentView = nil
    }

    func testAFastFlingAsksAtOnceForPhotosThatWereShown() throws {
        let images = FakeImageSource()
        let (view, window, scroll) = try makePhotoGrid(images)
        view.scroll(scroll, by: 6000)
        XCTAssertTrue(photoRows(images).isSuperset(of: shownRows(scroll)))
        view.scroll(scroll, by: 3000)
        images.loads = []
        try flick(view, speed: -14_000)
        advance(view, frames: 20)
        XCTAssertLessThan(scroll.scrollOffset.y, 6000)
        XCTAssertTrue(photoRows(images).isSuperset(of: 60...63))
        XCTAssertTrue(photoRows(images).isDisjoint(with: 70...75))
        window.contentView = nil
    }
}
