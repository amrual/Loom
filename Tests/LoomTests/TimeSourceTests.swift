import XCTest
@testable import LoomCore
import LoomCompiler

private extension LoomRustSession {
    static func clock(_ source: String) throws -> LoomRustSession {
        let page = LoomRustSession(document: try LoomCompiler.compile(source, libraries: .standard, trust: .untrusted), libraries: .standard, trust: .untrusted)
        page.activateSources()
        return page
    }
    var isWaiting: Bool { due.isFinite }

    @discardableResult func step(by seconds: Double) -> Bool {
        let now = clock + seconds
        windowClock = ({ now }, { now }, { now })
        guard deliver([.int(2), .int(0)]) != nil else { return false }
        flush()
        return root != nil
    }
}

final class TimeSourceTests: XCTestCase {
    func testMediaTimeUsesTheTraceClockInSeconds() throws {
        let before = Double(LoomTraceClock.uptimeNanoseconds()) / 1_000_000_000
        let now = try XCTUnwrap(LoomLibraries.standard.callPure("time.media", []).asDouble)
        XCTAssertGreaterThanOrEqual(now, before)
        XCTAssertLessThanOrEqual(now, Double(LoomTraceClock.uptimeNanoseconds()) / 1_000_000_000)
    }

    func testAlignedClockFiresWhenTheSystemClockChangesUntilCancelled() throws {
        let page = try LoomRustSession.clock("import time\nstate now = 0 from time.now(3_600_000)\nstate changes = 0\non change(name) { if name == \"now\" { changes += 1 } }\nText(\"\\(now)\")")
        XCTAssertTrue(page.isWaiting)
        let start = try XCTUnwrap(page.value(of: "changes")?.asInt)
        NotificationCenter.default.post(name: LoomAlignedClock.clockDidChange, object: nil)
        XCTAssertEqual(page.value(of: "changes"), .int(start + 1))
        page.stopSources()
        XCTAssertFalse(page.isWaiting)
        NotificationCenter.default.post(name: LoomAlignedClock.clockDidChange, object: nil)
        XCTAssertEqual(page.value(of: "changes"), .int(start + 1))
        #if canImport(Darwin)
        XCTAssertEqual(LoomAlignedClock.clockDidChange, .NSSystemClockDidChange)
        #endif
    }

    func testTheDateOfThePageIsTheOneOfTheHost() throws {
        var date = 1000.25
        LoomStandardLibrary.wallTime = { date }
        defer { LoomStandardLibrary.wallTime = nil }
        let page = try LoomRustSession.clock("import time\nstate now = 0 from time.now(1000)\nText(\"\\(now)\")")
        XCTAssertEqual(page.value(of: "now"), .double(1000.25))
        date = 1000.75
        XCTAssertTrue(page.step(by: 0.5))
        XCTAssertEqual(page.value(of: "now"), .double(1000.25))
        date = 1001
        XCTAssertTrue(page.step(by: 0.25))
        XCTAssertEqual(page.value(of: "now"), .double(1001))
        date = 2000.5
        XCTAssertTrue(page.step(by: 0.001))
        XCTAssertEqual(page.value(of: "now"), .double(2000.5), "the date moved on without the page")
    }

    func testWallTimeGoesToThePageOnlyAtAStartAWakeAndASetClock() throws {
        var date = 1000.0
        LoomStandardLibrary.wallTime = { date }
        defer { LoomStandardLibrary.wallTime = nil }
        let page = try LoomRustSession.clock("import time\nstate now = 0 from time.now(1000)\nText(\"\\(now)\")")
        var sent = [try XCTUnwrap(page.pageSession).wallAhead]
        func note(_ times: Int, _ now: Double, _ step: String) {
            if let ahead = page.pageSession?.wallAhead, ahead != sent.last {
                sent.append(ahead)
            }
            XCTAssertEqual(sent.count, times, step)
            XCTAssertEqual(page.value(of: "now")?.asDouble ?? 0, now, accuracy: 0.001, step)
        }
        func beats(asleep: Double = 0) {
            date += asleep
            for _ in 0..<100 {
                date += 1.000000001
                page.step(by: 1)
            }
        }
        beats()
        note(1, 1100, "start")
        beats(asleep: 3600)
        note(2, 4800, "wake")
        date = 50_000
        NotificationCenter.default.post(name: LoomAlignedClock.clockDidChange, object: nil)
        note(3, 50_000, "set clock")
        beats()
        note(3, 50_100, "beats")
        page.stopSources()
    }

    func testThePageRunsItsClocksUnlessTheAppHasItsOwn() throws {
        let libs = LoomLibraries.standard
        let source = "import time\nstate t = 5 from time.tick(40)\nstate now = 0 from time.now(1000, false)\nstate ms = 0 from time.frame()\nstate out = \"\"\non go() { out = str(await time.sleep(0)) }\nText(\"\\(t)\")"
        let document = try LoomCompiler.compile(source, libraries: libs, trust: .untrusted)
        func open(_ libraries: LoomLibraries) -> LoomRustSession? {
            let page = LoomHeadlessPage.open(document: document, libraries: libraries, trust: .untrusted)
            page?.activateSources()
            return page
        }
        let names = ["time.tick", "time.now", "time.frame", "time.sleep"]
        for name in names {
            XCTAssertTrue(libs.isAnsweredByRust(try XCTUnwrap(libs.function(name))), name)
            XCTAssertFalse(libs.isUnimplemented(name), name)
        }
        for name in names.dropLast() {
            XCTAssertNil(open(LoomDocumentScope().libraries(from: libs, grants: Set(names.filter { $0 != name }))), "\(name) is not granted")
        }
        let granted = try XCTUnwrap(open(LoomDocumentScope().libraries(from: libs, grants: Set(names))))
        XCTAssertEqual(granted.value(of: "t"), .int(0))
        XCTAssertEqual(granted.activeSubscriptions, 3)
        granted.stopSources()

        let own = LoomLibraries().merged(with: libs)
        own.implementSource("time.tick") { _, _, emit in emit(.string("own")); return {} }
        own.implementAsync("time.sleep") { _, call in call.reply(.string("own")) }
        XCTAssertEqual(names.map { own.isAnsweredByRust(own.function($0)!) }, [false, true, true, false])
        let page = try XCTUnwrap(open(own))
        XCTAssertEqual(page.value(of: "t"), .string("own"))
        XCTAssertTrue(page.handle("go"))
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        XCTAssertEqual(page.value(of: "out"), .string("own"))
        page.stopSources()
    }

    private func session(_ source: String) throws -> LoomRustSession {
        let document = try LoomCompiler.compile("import time\n" + source, libraries: .standard, trust: .untrusted)
        let session = LoomRustSession(document: document, libraries: .standard, trust: .untrusted)
        session.activateSources()
        return session
    }

    func testAFrameClockThatTheAppTakesOverWhileThePageIsHiddenIsGone() throws {
        let page = try session("state ms = 0 from time.frame()\nText(\"\\(ms)\")")
        XCTAssertEqual(page.value(of: "ms"), .int(0))
        page.suspendSources()
        let own = LoomLibraries().merged(with: .standard)
        own.implementSource("time.frame") { _, _, emit in emit(.double(1.5)); return {} }
        page.libraries = own
        page.activateSources()
        XCTAssertEqual(page.value(of: "ms"), .double(1.5))
        page.stopSources()
    }

    func testAHiddenPageAndACancelledSleepWaitOnlyForWhatIsLeft() throws {
        let sleeping = try session("state t = 0 from time.tick(100)\non go() { let _ = await time.sleep(5000) }\nText(\"\\(t)\")")
        XCTAssertTrue(sleeping.handle("go"))
        XCTAssertLessThan(sleeping.due - sleeping.clock, 0.2)
        sleeping.suspendSources()
        XCTAssertGreaterThan(sleeping.due - sleeping.clock, 4)
        let clock = sleeping.clock
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.3))
        XCTAssertEqual(sleeping.clock, clock, "nothing wakes a hidden page for its tick")
        sleeping.cancelPendingAwaits()
        XCTAssertEqual(sleeping.due, .infinity)

        let ticking = try session("state t = 0 from time.tick(5000)\non go() { let _ = await time.sleep(100) }\nText(\"\\(t)\")")
        XCTAssertTrue(ticking.handle("go"))
        XCTAssertLessThan(ticking.due - ticking.clock, 0.2)
        ticking.cancelPendingAwaits()
        XCTAssertGreaterThan(ticking.due - ticking.clock, 4)
        ticking.stopSources()
        XCTAssertEqual(ticking.due, .infinity)
    }

    func testOnlyARunningWallClockWatchesTheClockOfTheSystem() throws {
        let page = try session("state on = false\nstate now = 0 from time.now(60000, on)\nstate t = 0 from time.tick(600000)\nText(\"\\(now) \\(t)\")")
        func watches(_ expected: Bool, _ step: String) {
            XCTAssertEqual(page.clockNotice != nil, expected, step)
            XCTAssertEqual(page.wallTimer != nil, expected, step)
        }
        watches(false, "paused, and the tick has a deadline")
        page.set("on", .bool(true))
        _ = page.flush()
        watches(true, "running")
        page.set("on", .bool(false))
        _ = page.flush()
        watches(false, "paused again")
        XCTAssertTrue(page.due.isFinite)
        page.set("on", .bool(true))
        _ = page.flush()
        page.suspendSources()
        watches(false, "hidden")
        page.activateSources()
        watches(true, "shown")
        let own = LoomLibraries().merged(with: .standard)
        own.implementSource("time.now") { _, _, emit in emit(.double(7)); return {} }
        page.libraries = own
        XCTAssertEqual(page.value(of: "now"), .double(7))
        watches(false, "the app has its own")
        page.stopSources()

        let same = try session("state on = true\nstate now = 0 from time.now(600000, on)\nstate t = 0 from time.tick(100)\nText(\"\\(now) \\(t)\")")
        let due = same.due
        XCTAssertNotNil(same.wallTimer)
        same.set("on", .bool(false))
        XCTAssertEqual(same.due, due)
        XCTAssertNil(same.wallTimer)
        same.stopSources()
    }


    func testVeryLongClockIntervalsDoNotTrap() throws {
        for call in ["time.tick(100000000000000)", "time.now(100000000000000)"] {
            let page = try session("state t = 0 from \(call)\nText(\"\\(t)\")")
            XCTAssertGreaterThan(page.due - page.clock, 7e9, call)
            XCTAssertEqual(page.wallTimer != nil, call.hasPrefix("time.now"), call)
            page.stopSources()
            XCTAssertEqual(page.due, .infinity, call)
        }
    }
}

final class SourceRestartTests: XCTestCase {
    final class Probe {
        var subscribed: [[Value]] = []
        var cancelled = 0
        var calls: [LoomCall] = []
        var emitters: [(Value) -> Void] = []
    }

    func libraries(_ probe: Probe) -> LoomLibraries {
        let l = LoomLibraries([LoomLibrary(name: "probe", summary: "test", functions: [
            LoomFunction("watch", ["a", "b"], optional: 1, kind: .source, summary: "test source"),
        ])])
        l.implementSource("probe.watch") { [unowned probe] args, call, emit in
            probe.subscribed.append(args)
            probe.calls.append(call)
            probe.emitters.append(emit)
            emit(.int(args.first?.asInt ?? -1))
            return { [weak probe] in probe?.cancelled += 1 }
        }
        return l.merged(with: .standard)
    }

    func runtime(_ source: String, _ probe: Probe) throws -> LoomRustSession {
        let libs = libraries(probe)
        let doc = try LoomCompiler.compile(source, libraries: libs, trust: .untrusted)
        let r = LoomRustSession(document: doc, libraries: libs, trust: .untrusted)
        r.activateSources()
        _ = r.flush()
        return r
    }

    func testArgumentChangeResubscribesAndUnchangedDoesNot() throws {
        let probe = Probe()
        let r = try runtime("import probe\nstate run = 0\nstate n = 1\nstate other = 0\nstate v = 0 from probe.watch(run, n > 5)\nText(\"\\(v) \\(other)\")", probe)
        XCTAssertEqual(probe.subscribed, [[.int(0), .bool(false)]])
        XCTAssertEqual(r.value(of: "v"), .int(0))
        r.set("other", .int(7))
        _ = r.flush()
        r.set("n", .int(2))
        _ = r.flush()
        XCTAssertEqual(probe.subscribed.count, 1, "an unrelated slot or an argument whose value didn't change never resubscribes")
        XCTAssertEqual(probe.cancelled, 0)
        r.set("run", .int(1))
        _ = r.flush()
        XCTAssertEqual(probe.subscribed, [[.int(0), .bool(false)], [.int(1), .bool(false)]])
        XCTAssertEqual(probe.cancelled, 1)
        XCTAssertEqual(r.value(of: "v"), .int(1), "the new subscription's first value lands in the same flush")
        XCTAssertEqual(probe.calls.last?.previous, [.int(0), .bool(false)])
        XCTAssertEqual(probe.calls.last?.current, .int(0))
        r.set("n", .int(9))
        _ = r.flush()
        XCTAssertEqual(probe.subscribed.count, 3)
        XCTAssertEqual(probe.cancelled, 2)
        XCTAssertEqual(r.activeSubscriptions, 1)
        r.stopSources()
        XCTAssertEqual(probe.cancelled, 3)
        XCTAssertEqual(r.activeSubscriptions, 0)
    }

    func testConstantArgumentsNeverRecheck() throws {
        let probe = Probe()
        let r = try runtime("import probe\nstate x = 0\nstate v = 0 from probe.watch(3)\nText(\"\\(v) \\(x)\")", probe)
        let evaluations = r.stats.evaluations
        for i in 1...50 {
            r.set("x", .int(i))
            _ = r.flush()
        }
        XCTAssertEqual(probe.subscribed.count, 1)
        XCTAssertEqual(r.stats.evaluations - evaluations, 50, "only the Text re-evaluates; source arguments without slots are never re-read")
    }

    func testResubscribedRuntimeIsReleased() throws {
        let probe = Probe()
        var r: LoomRustSession? = try runtime("import probe\nimport time\nstate run = 0\nstate v = 0 from probe.watch(run)\nstate t = 0 from time.tick(33, 0, run)\nText(\"\\(v) \\(t)\")", probe)
        for i in 1...5 {
            r!.set("run", .int(i))
            _ = r!.flush()
        }
        XCTAssertEqual(probe.subscribed.count, 6)
        XCTAssertEqual(probe.cancelled, 5)
        weak let gone = r
        r = nil
        XCTAssertNil(gone)
        XCTAssertEqual(probe.cancelled, 6)
        probe.emitters.forEach { $0(.int(42)) }
    }

    final class FrameHost: LoomRuntimeDelegate {
        var asked = 0
        func loomRuntime(_ runtime: LoomRustSession, emitted name: String, args: [Value]) {}
        func loomRuntimeNeedsFlush(_ runtime: LoomRustSession) { asked += 1 }
    }

    func testAFrameNeedsNoMessageBesidesItsDrawing() throws {
        let doc = try LoomCompiler.compile("import time\nstate ms = 0 from time.frame()\nstate now = 0 from time.now(600000)\nRect().frame(width: ms, height: now)", libraries: .standard, trust: .untrusted)
        let host = FrameHost()
        let page = LoomRustSession(document: doc, libraries: .standard, trust: .untrusted)
        page.delegate = host
        page.activateSources()
        let session = try XCTUnwrap(page.pageSession)
        let start = session.clock
        let ahead = session.wallAhead
        host.asked = 0
        for number in 0...120 {
            XCTAssertTrue(session.render([.double(100), .double(100), .double(start + Double(number) / 60), .int(1), .double(1), .int(0), .null, .int(0)], []))
        }
        XCTAssertEqual(page.value(of: "ms"), .int(2000))
        XCTAssertEqual(session.clock, start, "every message to the page moves this clock")
        XCTAssertEqual(session.wallAhead, ahead)
        XCTAssertEqual(host.asked, 0)
        page.set("ms", .int(5))
        XCTAssertGreaterThan(session.clock, start)
        page.stopSources()
    }

    func testFrameSourceOfAPageThatIsNotDrawnStaysIdle() throws {
        let page = try LoomRustSession.clock("import time\nstate ms = 5 from time.frame()\nText(\"\\(ms)\")")
        for _ in 0..<3 {
            XCTAssertTrue(page.step(by: 0.1))
        }
        XCTAssertEqual(page.value(of: "ms"), .int(0))
        XCTAssertFalse(page.isWaiting)
    }
}
