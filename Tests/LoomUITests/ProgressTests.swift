import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ProgressTests: XCTestCase {
    func view(_ source: String) throws -> LoomMacPageView {
        return try rendered(source, width: 100, height: 100, encoded: true)
    }

    func testSliderPlaybackIgnoresASeekOutsideTheIntegerRange() throws {
        let v = try view("""
        state seek = 1.0
        ZStack { Slider(0.5, lineWidth: 4).linear([:]).playback(["duration": 10, "seek": seek]).frame(width: 80, height: 20) }
        """)
        for seek in [1e300, -1e300, Double.infinity, Double.nan] {
            v.runtime.set("seek", .double(seek))
            v.updateNow()
            XCTAssertTrue(v.isLive)
        }
    }
}

func linearBarState(_ view: LoomMacPageView, id: String) throws -> (progress: CGFloat, wait: Double) {
    let page = try XCTUnwrap(view.session.handle)
    view.updateNow()
    var bar = try XCTUnwrap(page.observe([.string("linearBar"), .string(id)]))
    let wait = try XCTUnwrap(bar.double())
    XCTAssertEqual(bar.byte(), 0)
    XCTAssertEqual(bar.byte(), 0)
    XCTAssertEqual(bar.count(), 0)
    let track = try XCTUnwrap(bar.rect()), fill = try XCTUnwrap(bar.rect())
    return (fill.width / track.width, wait)
}

#if DEBUG && os(macOS)
final class RustPageProgressTests: RustPageTestCase {
    func testLinearPlaybackResumesWhenTheViewReturnsToAWindow() throws {
        _ = try playPage("""
        VStack(spacing: 0) {
            Slider(0.8, lineWidth: 4).linear([:]).playback(["duration": 100, "offset": 10]).frame(width: 200, height: 20).id("playing")
            Slider(0.8, lineWidth: 4).linear([:]).playback(["duration": 100, "offset": 10, "speed": 0]).frame(width: 200, height: 20).id("paused")
        }
        """, size: CGSize(width: 200, height: 40)) { hand in
            func checkPaused() throws {
                let paused = try linearBarState(hand.view, id: "paused")
                XCTAssertEqual(paused.progress, 0.1, accuracy: 0.001)
                XCTAssertEqual(paused.wait, -1)
            }
            let window = try XCTUnwrap(hand.view.window)
            let before = try linearBarState(hand.view, id: "playing")
            XCTAssertEqual(before.progress, 0.1, accuracy: 0.03)
            XCTAssertGreaterThan(before.wait, 0)
            try checkPaused()
            window.contentView = nil
            hand.showFrame()
            window.contentView = hand.view
            hand.showFrame()
            let back = try linearBarState(hand.view, id: "playing")
            XCTAssertGreaterThanOrEqual(back.progress, before.progress)
            XCTAssertGreaterThan(back.wait, 0)
            let deadline = Date().addingTimeInterval(3)
            var progress = back.progress
            while progress == back.progress && Date() < deadline {
                hand.showFrame()
                progress = try linearBarState(hand.view, id: "playing").progress
            }
            XCTAssertGreaterThan(progress, back.progress)
            try checkPaused()
        }
    }

    private let rings = """
    state p = 0.1
    ScrollView {
        VStack(spacing: 0) {
            RadialProgress("fetching", progress: p).frame(width: 40, height: 40).background("#00000099").id("near")
            Rectangle().frame(width: 40, height: 300)
            RadialProgress("fetching", progress: p).frame(width: 40, height: 40).background("#00000099").id("far")
            Rectangle().frame(width: 40, height: 300)
        }
    }.frame(width: 100, height: 100).id("scroll")
    """

    func testProgressLayersAreReleased() throws {
        weak var weakView: LoomMacPageView?
        try autoreleasepool {
            let hand = try playPage("""
            state s = "fetching"
            ZStack { RadialProgress(s, progress: 0.4).frame(width: 40, height: 40).id("r"); InfiniteProgress().frame(width: 20, height: 20) }
            """, size: CGSize(width: 100, height: 100)) { hand in
                hand.view.runtime.set("s", .string("remote"))
                hand.view.updateNow()
                CATransaction.flush()
            }
            weakView = hand.view
        }
        let deadline = Date().addingTimeInterval(5)
        while weakView != nil && Date() < deadline {
            autoreleasepool { RunLoop.main.run(until: Date().addingTimeInterval(0.005)) }
        }
        XCTAssertNil(weakView)
    }

    private func arcs(in root: CALayer?) -> [CAShapeLayer] {
        guard let root else { return [] }
        return ((root as? CAShapeLayer).flatMap { $0.animation(forKey: "strokeEnd") != nil ? [$0] : nil } ?? []) + (root.sublayers ?? []).flatMap(arcs)
    }

    func testRingsSettleWhereverTheyAreInTheScroll() throws {
        _ = try playPage(rings, size: CGSize(width: 100, height: 100)) { hand in
            let view = hand.view
            let scroll = try XCTUnwrap(view.element(id: "scroll"))
            view.scroll(scroll, toOffset: 340, animated: false)
            view.updateNow()
            view.scroll(scroll, toOffset: 0, animated: false)
            view.updateNow()
            func shown() -> [CAShapeLayer] { arcs(in: view.content) }
            func resting(_ ring: CAShapeLayer) -> Bool { ring.strokeEnd == 0.9 && ring.presentation()?.strokeEnd == 0.9 }
            view.runtime.set("p", .double(0.9))
            view.updateNow()
            CATransaction.flush()
            XCTAssertEqual(shown().count, 2, "the ring in view and the ring far down the scroll")
            XCTAssertTrue(shown().allSatisfy { ($0.presentation()?.strokeEnd ?? 1) < 0.9 }, "both rings are still on their way")
            let deadline = Date().addingTimeInterval(5)
            while !shown().allSatisfy(resting) && Date() < deadline { hand.showFrame() }
            XCTAssertTrue(shown().allSatisfy(resting), "a ring never reached its progress")
            let landed = shown().map { $0.animation(forKey: "strokeEnd") }
            for _ in 0 ..< 6 {
                view.updateNow()
                CATransaction.flush()
                RunLoop.main.run(until: Date().addingTimeInterval(0.05))
            }
            XCTAssertTrue(shown().allSatisfy(resting))
            XCTAssertEqual(zip(shown().map { $0.animation(forKey: "strokeEnd") }, landed).filter { $0 === $1 }.count, 2, "a ring at rest is animated again")
            XCTAssertFalse(view.frameClock.isRunning, "frames are still running for rings at rest")
        }
    }
}
#endif
