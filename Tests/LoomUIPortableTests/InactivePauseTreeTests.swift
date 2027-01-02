import Foundation
import XCTest
@testable import LoomCore
@testable import LoomCoreAnimation
@testable import LoomUI

private final class StubPausableLayer: LoomPausableLayer {
    var frame = CGRect.zero
    var bounds = CGRect.zero
    var isHidden = false
    var holdsAnimations = false
    var pauses = 0
    let animations: [String: Bool]
    let children: [LoomPausableLayer]
    var animationNames: [String] { animations.keys.sorted() }

    init(_ animations: [String: Bool] = [:], children: [LoomPausableLayer] = []) {
        self.animations = animations
        self.children = children
    }

    func removeFromSuperlayer() {}
    func pauseAnimations() {
        holdsAnimations = true
        pauses += 1
    }
    func resumeAnimations() { holdsAnimations = false }
    func timingTracks(for keys: [String]) -> [LoomAnimationTimingTrack] { [] }
    func repeatsForever(_ name: String) -> Bool { animations[name] == true }
    func forEachPausableChild(_ body: (LoomPausableLayer) -> Void) {
        children.forEach(body)
    }
}

private final class StubStore: LoomPausedLayerStore {
    var paused: [LoomPausableLayer] = []

    func holdsPaused(_ layer: LoomPausableLayer) -> Bool { paused.contains { $0 === layer } }
    func notePaused(_ layer: LoomPausableLayer) { paused.append(layer) }
}

final class InactivePauseTreeTests: XCTestCase {
    func testPausesTheTopmostRepeatingLayersOnce() {
        let inner = StubPausableLayer(["pulse": true])
        let outer = StubPausableLayer(["spin": true], children: [inner])
        let still = StubPausableLayer(["fade": false])
        let root = StubPausableLayer(children: [outer, still])
        let store = StubStore()
        LoomInactivePauseTree.pauseRepeating(in: root, store: store)
        LoomInactivePauseTree.pauseRepeating(in: root, store: store)
        XCTAssertEqual(outer.pauses, 1)
        XCTAssertEqual(inner.pauses, 0)
        XCTAssertEqual(still.pauses, 0)
        XCTAssertEqual(store.paused.count, 1)
    }

    func testWalksPastALayerHeldBySomeoneElse() {
        let inner = StubPausableLayer(["pulse": true])
        let held = StubPausableLayer(["spin": true], children: [inner])
        held.holdsAnimations = true
        let store = StubStore()
        LoomInactivePauseTree.pauseRepeating(in: held, store: store)
        XCTAssertEqual(held.pauses, 0)
        XCTAssertEqual(inner.pauses, 1)
        XCTAssertFalse(store.holdsPaused(held))
    }

    func testRepeatsForeverLooksAtEveryAnimation() {
        for (animations, pauses) in [(["a": false, "b": true], 1), (["a": false], 0), ([:], 0)] {
            let layer = StubPausableLayer(animations)
            LoomInactivePauseTree.pauseRepeating(in: layer, store: StubStore())
            XCTAssertEqual(layer.pauses, pauses)
        }
    }
}
