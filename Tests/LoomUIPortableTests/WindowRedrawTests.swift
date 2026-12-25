#if LOOM_PORTABLE
import Foundation
import LoomCore
import LoomCoreAnimation
import LoomNavigation
@testable import LoomUI
import XCTest

final class WindowRedrawTests: XCTestCase {
    private let first = LoomViewWindow(size: CGSize(width: 100, height: 100)), second = LoomViewWindow(size: CGSize(width: 100, height: 100))
    private let now = LoomHostMotion.now, asks = LoomHostMotion.onNeedsFrame, asksWindow = LoomHostMotion.onNeedsWindowFrame
    private var time = 0.0, everywhere = 0, asked: [ObjectIdentifier] = []

    override func setUp() {
        time = max(LoomHostMotion.latest, LoomHostClock.now)
        LoomHostMotion.now = { [unowned self] in time }
        LoomHostMotion.onNeedsFrame = { [unowned self] in everywhere += 1 }
        LoomHostMotion.onNeedsWindowFrame = { [unowned self] in asked.append(ObjectIdentifier($0)) }
    }

    override func tearDown() { (LoomHostMotion.now, LoomHostMotion.onNeedsFrame, LoomHostMotion.onNeedsWindowFrame) = (now, asks, asksWindow) }

    private func windows(_ change: () -> Void) -> Set<ObjectIdentifier> {
        (everywhere, asked) = (0, [])
        change()
        XCTAssertEqual(everywhere, 0)
        return Set(asked)
    }

    private func hostedLayer(in window: LoomViewWindow) -> SimpleLayer {
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 50, height: 50))
        window.root.addSubview(LoomLayerView(layer))
        return layer
    }

    private func advance(by seconds: Double) {
        time += seconds
        LoomHostMotion.advance(to: time)
    }

    private func moves(_ window: LoomViewWindow) -> Bool { LoomHostMotion.isRunning(in: window) }

    func testAChangedViewAsksOnlyItsWindow() {
        let view = LoomHostView(frame: CGRect(x: 0, y: 0, width: 10, height: 10)), only: Set = [ObjectIdentifier(first)]
        first.root.addSubview(view)
        XCTAssertEqual(windows { view.backgroundColor = .black }, only)
        XCTAssertEqual(windows { view.frame.origin.x = 5 }, only)
        XCTAssertEqual(windows { view.removeFromSuperview() }, only)
        everywhere = 0
        view.backgroundColor = .clear
        XCTAssertEqual(everywhere, 1)
    }

    func testAChangedLayerAsksOnlyItsWindow() {
        let layer = hostedLayer(in: second), child = SimpleLayer(frame: layer.bounds), mask = SimpleLayer(frame: layer.bounds), only: Set = [ObjectIdentifier(second)]
        layer.addSublayer(child)
        child.mask = mask
        for changed in [layer, child, mask] { XCTAssertEqual(windows { changed.backgroundColor = .black }, only) }
    }

    func testOnlyTheWindowOfAMovingViewKeepsDrawing() {
        let view = LoomHostView(frame: CGRect(x: 0, y: 0, width: 10, height: 10)), timing = LoomAnimationTiming(kind: .timing("easeOut"), duration: 0.01, delay: 0)
        first.root.addSubview(view)
        for start in [{ view.slide(from: CGPoint(x: 20, y: 0), timing, completion: nil) }, { view.fade(from: 0, to: 1, timing, completion: nil) }] {
            start()
            advance(by: 0.005)
            XCTAssertTrue(moves(first))
            XCTAssertFalse(moves(second))
            advance(by: 0.01)
            XCTAssertFalse(moves(first))
        }
    }

    func testOnlyTheWindowOfAMovingLayerKeepsDrawing() {
        let layer = hostedLayer(in: first), other = hostedLayer(in: second)
        layer.animateAlpha(from: 0, to: 1, duration: 0.01)
        advance(by: 0.005)
        XCTAssertTrue(moves(first))
        XCTAssertFalse(moves(second))
        other.play(for: 0.03, holds: false) { _ in LoomLayerKeyframes.Pose() }
        advance(by: 0.01)
        XCTAssertFalse(moves(first))
        XCTAssertTrue(moves(second))
        other.removeKeyframes()
        XCTAssertFalse(moves(second))
    }

    func testAMotionWithoutAWindowKeepsEveryWindowDrawing() {
        let view = LoomHostView(frame: CGRect(x: 0, y: 0, width: 10, height: 10))
        view.slide(from: CGPoint(x: 20, y: 0), LoomAnimationTiming(kind: .timing("easeOut"), duration: 0.01, delay: 0), completion: nil)
        XCTAssertTrue(moves(first))
        XCTAssertTrue(moves(second))
        first.root.addSubview(view)
        XCTAssertTrue(moves(first))
        XCTAssertFalse(moves(second))
        view.stopSliding()
        XCTAssertFalse(moves(first))
    }
}
#endif
