import XCTest
import LoomBridge
@testable import LoomCompiler
@testable import LoomCore

final class AsyncRuntimeTests: XCTestCase {
    private final class ProbeDelegate: LoomRuntimeDelegate {
        var emitted: [(String, [Value], Bool)] = []
        var flushRequests = 0
        func loomRuntimeNeedsFlush(_ runtime: LoomRustSession) { flushRequests += 1 }
        func loomRuntime(_ runtime: LoomRustSession, emitted name: String, args: [Value]) {
            emitted.append((name, args, Thread.isMainThread))
        }
    }

    private func makeLibraries(
        onFetch: @escaping ([Value], LoomCall) -> Void = { _, _ in },
        onSend: @escaping ([Value], LoomCall) -> Void = { _, _ in }
    ) -> LoomLibraries {
        let api = LoomLibrary(name: "api", summary: "Test async library.", functions: [
            LoomFunction("fetch", ["id"], kind: .async, access: .public, summary: "Async fetch."),
            LoomFunction("send", ["amount"], kind: .async, access: .user, summary: "Async send."),
            LoomFunction("missing", [], kind: .async, access: .public, summary: "Unimplemented async."),
        ])
        let libs = LoomLibraries.standard.merged(with: LoomLibraries([api]))
        libs.implementAsync("api.fetch", onFetch)
        libs.implementAsync("api.send", onSend)
        return libs
    }

    private func spin(_ seconds: TimeInterval = 0.05, until condition: () -> Bool = { false }) {
        let deadline = Date().addingTimeInterval(seconds)
        while !condition() && Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.005))
        }
    }

    func testAnimatedSetOfTheSameValueDoesNotAnimateALaterFlush() throws {
        let rt = LoomRustSession(document: try LoomCompiler.compile("""
        state title = "Inbox"
        state badge = "1"
        Text(title + badge)
        """))
        _ = rt.flush()
        rt.set("title", .string("Inbox"), animation: 0.3)
        rt.set("badge", .string("2"))
        XCTAssertEqual(rt.flush().animation, 0)
        rt.set("title", .string("Sent"), animation: 0.3)
        XCTAssertEqual(rt.flush().animation, 0.3)
    }

    func testTimerCancellationInvalidatesTicksBeforeCallingClock() throws {
        let rt = try loomRuntime("""
        state count = 0
        on start() { every(1) { count += 1 } }
        Text("ok")
        """, trust: .app)
        var ticks: [() -> Void] = []
        rt.actionTimerClock = { [weak rt] _, _, fire in
            ticks.append(fire)
            let restart = ticks.count == 1
            return {
                fire()
                if restart { rt?.handle("start") }
            }
        }
        XCTAssertTrue(rt.handle("start"))
        rt.cancelScheduledActions()
        XCTAssertEqual(rt.value(of: "count"), .int(0))
        XCTAssertEqual(ticks.count, 2)
        for tick in ticks { tick() }
        XCTAssertEqual(rt.value(of: "count"), .int(1))
        rt.cancelScheduledActions()
        XCTAssertEqual(rt.value(of: "count"), .int(1))
    }

    func testCancellingSuspendedAwaitsPreservesRunningExclusiveHandler() throws {
        var calls: [LoomCall] = []
        let libs = makeLibraries(onFetch: { _, call in calls.append(call) })
        let rt = try loomRuntime("""
        import time
        import api
        exclusive on load() {
            time.cancelAwaits()
            let _ = await api.fetch(1)
        }
        Text("ok")
        """, libraries: libs, trust: .app)
        XCTAssertTrue(rt.handle("load"))
        XCTAssertTrue(rt.handle("load"))
        XCTAssertEqual(calls.count, 1)
        XCTAssertFalse(try XCTUnwrap(calls.first).isCancelled)
        rt.cancelPendingAwaits()
        XCTAssertTrue(try XCTUnwrap(calls.first).isCancelled)
        XCTAssertTrue(rt.handle("load"))
        XCTAssertEqual(calls.count, 2)
        rt.cancelPendingAwaits()
    }

    func testResumedActionRecordsHandledAndForwardedEvents() throws {
        try XCTSkipUnless(LoomDiagnostics.isAvailable)
        let libs = makeLibraries(onFetch: { _, call in call.reply(.int(7)) })
        let doc = try LoomCompiler.compile("""
        import api
        state count = 0
        on received(amount) { count = amount }
        on load() {
            let amount = await api.fetch(1)
            emit("received", amount)
            emit("forwarded", amount)
        }
        Text("ok")
        """, libraries: libs, trust: .app)
        let diagnostics = LoomDiagnostics()
        let rt = diagnostics.withRecording { LoomRustSession(document: doc, libraries: libs, trust: .app) }
        var entries: [LoomDiagnostics.Entry] = []
        diagnostics.onEntry = { entry in
            if entry.name == "received" || entry.name == "forwarded" { entries.append(entry) }
        }
        XCTAssertTrue(rt.handle("load"))
        spin(1) { rt.pendingAwaitCount == 0 }
        XCTAssertEqual(rt.value(of: "count"), .int(7))
        XCTAssertEqual(entries.map(\.kind), ["handled", "event"])
        XCTAssertEqual(entries.map(\.name), ["received", "forwarded"])
        for entry in entries { XCTAssertEqual(entry.arguments, [.int(7)]) }
    }

    func testBackgroundQueueReplyResumesOnMainThread() throws {
        let delegate = ProbeDelegate()
        let libs = makeLibraries(onFetch: { args, call in
            DispatchQueue.global(qos: .userInitiated).async {
                call.reply(.string("bg-\(args[0].text)"))
            }
        })
        let rt = try loomRuntime("""
        import api
        state result = ""
        on go() {
            let v = await api.fetch("hello")
            result = v
            emit("done", v)
        }
        Text(result)
        """, libraries: libs, trust: .app)
        rt.delegate = delegate
        rt.handle("go")
        spin(1.0) { !delegate.emitted.isEmpty }
        XCTAssertEqual(rt.value(of: "result"), .string("bg-hello"))
        XCTAssertEqual(delegate.emitted.count, 1)
        XCTAssertEqual(delegate.emitted[0].0, "done")
        XCTAssertEqual(delegate.emitted[0].1, [.string("bg-hello")])
        XCTAssertTrue(delegate.emitted[0].2)
        XCTAssertGreaterThan(delegate.flushRequests, 0)
    }

    func testCancellationOnCloseAndReplacementDropsLateReplies() throws {
        var held: [LoomCall] = []
        var cancelledIds: [UInt64] = []
        let libs = makeLibraries(onFetch: { _, call in
            call.onCancel { cancelledIds.append(call.id) }
            held.append(call)
        })
        let doc = try LoomCompiler.compile("""
        import api
        state value = "initial"
        on run() {
            try {
                value = await api.fetch(1)
            } catch err {
                value = "err:" + str(err)
            }
        }
        Text(value)
        """, libraries: libs, trust: .app)

        let rt1 = LoomRustSession(document: doc, libraries: libs, trust: .app)
        rt1.handle("run")
        XCTAssertEqual(rt1.pendingAwaitCount, 1)
        let firstCall = try XCTUnwrap(held.first)
        XCTAssertFalse(firstCall.isCancelled)

        rt1.cancelPendingAwaits()
        XCTAssertEqual(rt1.pendingAwaitCount, 0)
        XCTAssertTrue(firstCall.isCancelled)
        XCTAssertEqual(cancelledIds, [firstCall.id])

        firstCall.reply(.string("late"))
        firstCall.fail(.string("lateErr"))
        spin(0.05)
        XCTAssertEqual(rt1.value(of: "value"), .string("initial"))

        rt1.handle("run")
        XCTAssertEqual(rt1.pendingAwaitCount, 1)
        let secondCall = try XCTUnwrap(held.last)
        let rt2 = LoomRustSession(document: doc, libraries: libs, trust: .app)
        rt1.replacement = rt2
        XCTAssertEqual(rt1.pendingAwaitCount, 0)
        XCTAssertTrue(secondCall.isCancelled)
        secondCall.reply(.string("afterReplace"))
        spin(0.05)
        XCTAssertEqual(rt1.value(of: "value"), .string("initial"))
        XCTAssertEqual(rt2.value(of: "value"), .string("initial"))

        rt2.handle("run")
        let queued = try XCTUnwrap(held.last)
        queued.reply("old")
        rt2.trust = .user
        rt2.handle("run")
        let fresh = try XCTUnwrap(held.last)
        XCTAssertEqual(queued.id, fresh.id)
        awaitMain()
        XCTAssertEqual(rt2.failure as? LoomPageFailure, .stale)
        XCTAssertEqual(rt2.value(of: "value"), .string("initial"))
        XCTAssertEqual(rt2.pendingAwaitCount, 1)
        fresh.reply("new")
        awaitMain()
        XCTAssertEqual(rt2.value(of: "value"), .string("new"))
        XCTAssertEqual(rt2.pendingAwaitCount, 0)
    }

    func testWaivedTimeoutWaitsAtAppTrustOnly() throws {
        var held: [LoomCall] = []
        let libs = makeLibraries(onFetch: { _, call in
            call.waiveTimeout()
            held.append(call)
        })
        let source = """
        import api
        state status = ""
        on go() {
            try {
                let v = await api.fetch(1)
                status = "ok:" + str(v)
            } catch err {
                status = "err:" + str(err)
            }
        }
        on both() {
            try {
                let v = await all(api.fetch(1), api.fetch(2))
                status = "all:" + str(v[0]) + str(v[1])
            } catch err {
                status = "err:" + str(err)
            }
        }
        Text(status)
        """
        let rt = LoomRustSession(document: try LoomCompiler.compile(source, libraries: libs, trust: .app), libraries: libs, trust: .app)
        rt.defaultAwaitTimeout = 0.04
        rt.handle("go")
        spin(0.2)
        XCTAssertEqual(rt.value(of: "status"), .string(""))
        XCTAssertEqual(rt.pendingAwaitCount, 1)
        held[0].reply(.string("late"))
        spin(0.2) { rt.value(of: "status") == .string("ok:late") }
        XCTAssertEqual(rt.value(of: "status"), .string("ok:late"))

        rt.handle("both")
        spin(0.2)
        XCTAssertEqual(rt.pendingAwaitCount, 2)
        held[1].reply(.string("a"))
        held[2].reply(.string("b"))
        spin(0.2) { rt.value(of: "status") == .string("all:ab") }
        XCTAssertEqual(rt.value(of: "status"), .string("all:ab"))

        let user = LoomRustSession(document: try LoomCompiler.compile(source, libraries: libs, trust: .user), libraries: libs, trust: .user)
        user.defaultAwaitTimeout = 0.04
        user.handle("go")
        spin(0.5) { user.value(of: "status") == .string("err:timeout") }
        XCTAssertEqual(user.value(of: "status"), .string("err:timeout"))
        XCTAssertTrue(held[3].isCancelled)
    }

    func testDoubleReplyIsIgnored() throws {
        var call: LoomCall?
        let libs = makeLibraries(onFetch: { _, c in call = c })
        let doc = try LoomCompiler.compile("""
        import api
        state hits = 0
        state last = ""
        on go() {
            try {
                let v = await api.fetch(1)
                hits += 1
                last = str(v)
            } catch err {
                hits += 100
                last = str(err)
            }
        }
        Text(last)
        """, libraries: libs, trust: .app)
        let rt = LoomRustSession(document: doc, libraries: libs, trust: .app)
        rt.handle("go")
        call?.reply(.string("first"))
        call?.reply(.string("second"))
        call?.fail(.string("lateError"))
        spin(0.1)
        XCTAssertEqual(rt.value(of: "hits"), .int(1))
        XCTAssertEqual(rt.value(of: "last"), .string("first"))
    }

    func testNoRuntimeLeakWithPendingAwaitsAndHeldCalls() throws {
        var heldCalls: [LoomCall] = []
        var cancelledCount = 0
        let libs = makeLibraries(onFetch: { _, call in
            call.onCancel { cancelledCount += 1 }
            heldCalls.append(call)
        })
        let doc = try LoomCompiler.compile("""
        import api
        state x = 0
        exclusive on go() {
            x = await api.fetch(1)
        }
        Text("\\(x)")
        """, libraries: libs, trust: .app)

        weak var weakRuntime: LoomRustSession?
        autoreleasepool {
            let rt = LoomRustSession(document: doc, libraries: libs, trust: .app)
            weakRuntime = rt
            rt.handle("go")
            XCTAssertEqual(rt.pendingAwaitCount, 1)
        }
        XCTAssertNil(weakRuntime, "LoomRustSession leaked with pending await")
        XCTAssertEqual(cancelledCount, 1)
        XCTAssertEqual(heldCalls.count, 1)
        XCTAssertTrue(heldCalls[0].isCancelled)
        heldCalls[0].reply(.int(999))
        spin(0.05)
    }

    func testHostInvokesAsyncFunctionsByNameUnderTheCallersTrust() {
        var calls: [[Value]] = []
        let libs = makeLibraries(onFetch: { args, call in
            calls.append(args)
            call.reply(.string("got \(args[0].text)"))
        }, onSend: { args, call in
            calls.append(args)
            call.reply(.null)
        })
        var results: [Result<Value, LoomCallError>] = []
        func call(_ trust: LoomTrust) -> LoomCall {
            LoomCall(trust: trust, token: LoomCallToken { results.append($0) }, send: { _, _ in })
        }

        XCTAssertNil(libs.invokeAsync("api.fetch", [.int(7)], call(.untrusted)))
        XCTAssertEqual(calls, [[.int(7)]])
        if case let .success(value) = results.last { XCTAssertEqual(value, .string("got 7")) } else { XCTFail("no reply") }

        XCTAssertEqual(libs.invokeAsync("api.send", [.int(1)], call(.untrusted)), "api.send needs user access; this screen is untrusted")
        XCTAssertNil(libs.invokeAsync("api.send", [.int(1)], call(.user)))
        XCTAssertEqual(libs.invokeAsync("api.nothing", [], call(.app)), "unknown function api.nothing")
        XCTAssertEqual(libs.invokeAsync("api.missing", [], call(.app)), "unimplemented")
        XCTAssertEqual(libs.invokeAsync("api.fetch", [], call(.app)), "api.fetch takes 1 arguments, not 0")
        XCTAssertEqual(libs.invokeAsync("format.number", [.int(1)], call(.app)), "unknown function format.number")
        let guarded = LoomFunction("send", ["a", "b"], optional: 1, kind: .async, access: .user, sensitive: .money, summary: "")
        libs.declare(LoomLibrary(name: "api", summary: "", functions: [guarded]))
        let restricted = libs.refusingSensitive()
        XCTAssertEqual(restricted.invokeAsync("api.send", [], call(.untrusted)), "api.send needs user access; this screen is untrusted")
        XCTAssertEqual(restricted.invokeAsync("api.send", [1], call(.app)), LoomSensitivity.money.refusal("api.send"))
        XCTAssertEqual(libs.invokeAsync("api.send", [], call(.app)), "api.send takes 1...2 arguments, not 0")
        XCTAssertEqual(libs.invokeAsync("api.fetch", [1], call(.app)), "unknown function api.fetch")
        XCTAssertEqual(calls.count, 2)
        let other = LoomLibrary(name: "catalog.sub", summary: "", functions: [LoomFunction("fetch", kind: .async, access: .app, summary: "")])
        let both = LoomLibraries([LoomLibrary(name: "catalog", summary: "", functions: [LoomFunction("sub.fetch", summary: "")]), other])
        both.declare(LoomLibrary(name: "catalog", summary: "", functions: []))
        XCTAssertEqual(both.function("catalog.sub.fetch", kind: .async)?.access, .app)
        XCTAssertNotNil(both.violation(functionNames: ["catalog.sub.fetch"], trust: .user))
        XCTAssertEqual(results.count, 2)
    }
}

#if !canImport(ObjectiveC)
func autoreleasepool<Result>(invoking body: () throws -> Result) rethrows -> Result {
    try body()
}
#endif
