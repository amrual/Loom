import XCTest
import LoomCompiler
import LoomCore
@testable import LoomUI

final class KeyframeMirrorRegistryTests: XCTestCase {
    private final class MockTarget: LoomKeyframeTarget {
        var applied: [(frames: LoomKeyframes, options: LoomKeyframeMirrorOptions, hasCompletion: Bool)] = []
        var completions: [() -> Void] = []
        var removedCount = 0

        func applyKeyframes(_ k: LoomKeyframes, _ options: LoomKeyframeMirrorOptions, completion: (() -> Void)?) {
            applied.append((k, options, completion != nil))
            if let completion { completions.append(completion) }
        }

        func removeKeyframes() {
            removedCount += 1
        }
    }

    private func makeFrames(_ from: Double, _ to: Double) throws -> LoomKeyframes {
        try XCTUnwrap(LoomKeyframes.parse(.record([
            "opacity": .list([.double(from), .double(to)]),
            "duration": .double(0.3),
        ])))
    }

    private func mirror(_ id: String, _ target: MockTarget, holds: Bool = false, completion: (() -> Void)? = nil) -> LoomKeyframeMirror {
        LoomKeyframeMirror(id: id, target: target, options: {
            LoomKeyframeMirrorOptions(maximumDuration: LoomLimits.of($0).duration, maximumRepeats: 3, maximumBlur: 12, holdsLastFrame: holds)
        }, completion: completion)
    }

    func testMirrorAppliesDeduplicatesReappliesAndConsumesCompletionOnce() throws {
        let first = try makeFrames(0, 1)
        let second = try makeFrames(1, 0)
        var table: [String: LoomKeyframes] = ["hero": first]
        var mirrors: [LoomKeyframeMirror] = []
        let target = MockTarget()
        var completed = 0

        XCTAssertTrue(mirrors.add(mirror("hero", target, holds: true) { completed += 1 }, onto: target, table["hero"], .untrusted))
        XCTAssertEqual(target.applied.count, 1)
        XCTAssertTrue(target.applied[0].hasCompletion)
        XCTAssertEqual(target.applied[0].frames, first)
        XCTAssertEqual(target.applied[0].options.maximumDuration, 10)
        XCTAssertEqual(target.applied[0].options.maximumRepeats, 3)
        XCTAssertEqual(target.applied[0].options.maximumBlur, 12)
        XCTAssertTrue(target.applied[0].options.flipped)
        XCTAssertTrue(target.applied[0].options.holdsLastFrame)
        XCTAssertFalse(target.applied[0].options.completesWhenCut)
        target.completions.first?()
        XCTAssertEqual(completed, 1)

        mirrors.sync(.untrusted) { table[$0] }
        XCTAssertEqual(target.applied.count, 1)

        table["hero"] = second
        mirrors.sync(.app) { table[$0] }
        XCTAssertEqual(target.applied.count, 2)
        XCTAssertEqual(target.applied[1].frames, second)
        XCTAssertEqual(target.applied[1].options.maximumDuration, 600, "the limits follow the trust of the page")
        XCTAssertFalse(target.applied[1].hasCompletion)

        table["hero"] = nil
        mirrors.sync(.app) { table[$0] }
        XCTAssertEqual(target.removedCount, 1)
        XCTAssertNil(mirrors.first?.applied)

        XCTAssertFalse(mirrors.add(mirror("missing", target), onto: target, table["missing"], .app))
        XCTAssertEqual(target.removedCount, 2)
    }

    func testStopPrunesDeadTargets() throws {
        let frames = try makeFrames(0, 1)
        var mirrors: [LoomKeyframeMirror] = []
        let kept = MockTarget()
        let stopped = MockTarget()

        _ = mirrors.add(mirror("a", kept), onto: kept, frames, .app)
        _ = mirrors.add(mirror("b", stopped), onto: stopped, frames, .app)
        do {
            let ephemeral = MockTarget()
            _ = mirrors.add(mirror("c", ephemeral), onto: ephemeral, frames, .app)
        }
        XCTAssertEqual(mirrors.count, 3)

        mirrors.stop(onto: stopped)
        XCTAssertEqual(stopped.removedCount, 1)
        XCTAssertEqual(kept.removedCount, 0)
        XCTAssertEqual(mirrors.map(\.id), ["a"])
    }

    #if LOOM_PORTABLE
    func testThePageLimitsAMirrorByItsTrustAndForgetsItWithoutARemoval() throws {
        for (trust, limits) in [(LoomTrust.untrusted, (10.0, Float(100), 30.0)), (.app, (600, .infinity, 200))] {
            let source = "Rect().frame(width: 10, height: 10).keyframes(opacity: [1, 0], duration: 0.3).id(\"fade\")"
            let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }),
                                frame: CGRect(x: 0, y: 0, width: 50, height: 50), trust: trust)
            let target = MockTarget()
            XCTAssertTrue(view.mirrorKeyframes(of: "fade", onto: target, flipped: false, completesWhenCut: true))
            let options = try XCTUnwrap(target.applied.first?.options)
            XCTAssertEqual(options.maximumDuration, limits.0)
            XCTAssertEqual(options.maximumRepeats, limits.1)
            XCTAssertEqual(options.maximumBlur, limits.2)
            XCTAssertFalse(options.flipped)
            XCTAssertFalse(options.holdsLastFrame)
            XCTAssertTrue(options.completesWhenCut)
            view.forgetKeyframeMirrors()
            XCTAssertTrue(view.keyframeMirrors.isEmpty)
            XCTAssertEqual(target.removedCount, 0)
            XCTAssertTrue(view.playKeyframes(of: "fade", onto: target))
            XCTAssertEqual(target.applied.last?.options.maximumDuration, limits.0)
        }
    }
    #endif
}
