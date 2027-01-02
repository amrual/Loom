import LoomCoreAnimation
import XCTest

final class FrameClockStateTests: XCTestCase {
    func testRegistryThrottlesOrdersAndSnapshotsReentrantly() {
        let registry = LoomFrameClockRegistry()
        var events: [String] = []
        var secondId = -1

        let firstId = registry.add(maxFps: 10, fast: false) { dt in
            events.append("1:\(String(format: "%.2f", dt))")
            registry.remove(secondId)
        }
        secondId = registry.add(maxFps: 0, fast: true) { dt in
            events.append("2:\(String(format: "%.2f", dt))")
        }

        XCTAssertEqual(registry.count, 2)
        XCTAssertTrue(registry.wantsFast)

        var traceTags: [String] = []
        registry.deliver(
            at: 10.0,
            onSubscriberTick: { id, fast, run in
                traceTags.append("\(id)\(fast ? "f" : "")")
                run()
            },
            afterTicks: {
                events.append("after")
            }
        )

        XCTAssertEqual(traceTags, ["\(firstId)", "\(secondId)f"])
        XCTAssertEqual(events, ["1:0.00", "2:0.00", "after"])
        XCTAssertEqual(registry.count, 1)
        XCTAssertFalse(registry.wantsFast)

        events.removeAll()
        registry.deliver(at: 10.089)
        XCTAssertTrue(events.isEmpty)

        registry.deliver(at: 10.091)
        XCTAssertEqual(events, ["1:0.09"])

        events.removeAll()
        registry.resetLastTimestamps(to: 20.0)
        registry.deliver(at: 20.05)
        XCTAssertTrue(events.isEmpty)

        registry.deliver(at: 20.10)
        XCTAssertEqual(events, ["1:0.10"])
    }

    func testNestedDeliverySeesReplacementsWhileTheOuterSnapshotKeepsRemovedTicks() {
        let registry = LoomFrameClockRegistry()
        var events: [String] = []
        var first = -1, second = -1
        first = registry.add(maxFps: 0) { [unowned registry] _ in
            events.append("first")
            registry.remove(first)
            registry.remove(second)
            registry.remove(second)
            XCTAssertFalse(registry.wantsFast)
            _ = registry.add(maxFps: 0) { _ in events.append("new") }
            registry.deliver(at: 1)
        }
        second = registry.add(maxFps: 0, fast: true) { _ in events.append("second") }
        _ = registry.add(maxFps: 10) { _ in events.append("last") }
        registry.deliver(at: 1, afterTicks: { events.append("after") })
        XCTAssertEqual(events, ["first", "last", "new", "second", "after"])
        XCTAssertEqual(registry.count, 2)
        registry.deliver(at: 1.01)
        XCTAssertEqual(events.last, "new")
        XCTAssertEqual(events.count, 6)
    }

    func testNextTickIsTheEarliestTimeASubscriberMayRun() {
        let registry = LoomFrameClockRegistry()
        var passed: [Double] = []
        XCTAssertNil(registry.nextTick(after: 0))
        let capped = registry.add(maxFps: 10, initialTimestamp: 0) { passed.append($0) }
        XCTAssertEqual(registry.nextTick(after: 0) ?? 0, 0.09, accuracy: 1e-9)
        registry.deliver(at: 0.05)
        XCTAssertEqual(passed, [])
        registry.deliver(at: 0.1)
        XCTAssertEqual(passed, [0.1])
        XCTAssertEqual(registry.nextTick(after: 0.12) ?? 0, 0.19, accuracy: 1e-9)

        _ = registry.add(maxFps: 1) { _ in }
        XCTAssertEqual(registry.nextTick(after: 0.12), 0.12)
        registry.deliver(at: 0.12)
        XCTAssertEqual(registry.nextTick(after: 0.12) ?? 0, 0.19, accuracy: 1e-9)
        registry.remove(capped)
        XCTAssertEqual(registry.nextTick(after: 0.12) ?? 0, 1.02, accuracy: 1e-9)
        _ = registry.add(maxFps: 0, initialTimestamp: 0.12) { _ in }
        XCTAssertEqual(registry.nextTick(after: 0.12), 0.12)
    }

    func testAPauseCountsForTheRateButNotForTheStep() {
        let registry = LoomFrameClockRegistry()
        var passed: [Double] = []
        _ = registry.add(maxFps: 10, initialTimestamp: 0.1) { passed.append($0) }
        registry.pause(for: 0.02)
        registry.deliver(at: 0.2)
        registry.deliver(at: 0.3)
        XCTAssertEqual(passed.count, 2)
        XCTAssertEqual(passed.first ?? 0, 0.08, accuracy: 1e-9)
        XCTAssertEqual(passed.last ?? 0, 0.1, accuracy: 1e-9)
    }

    func testIntervalsRespectTrustAndNonFiniteRates() {
        let cases: [(Double, Bool, Double)] = [(0, false, 0), (0, true, 1 / 30), (-1, false, 0), (-1, true, 1 / 30), (24, false, 1 / 24), (24, true, 1 / 24), (60, false, 1 / 60), (60, true, 1 / 30), (.nan, false, 0), (.nan, true, 1 / 30), (.infinity, false, 0), (.infinity, true, 1 / 30), (-.infinity, false, 0), (-.infinity, true, 1 / 30)]
        for (fps, untrusted, expected) in cases {
            XCTAssertEqual(LoomFrameClockRegistry.interval(maxFps: fps, untrusted: untrusted), expected)
            let registry = LoomFrameClockRegistry()
            _ = registry.add(maxFps: fps, initialTimestamp: 0, untrusted: untrusted) { _ in }
            XCTAssertEqual(registry.nextTick(after: 0), expected * 0.9)
        }
    }
}
