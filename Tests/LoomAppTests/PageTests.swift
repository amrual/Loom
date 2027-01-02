import XCTest
import LoomApp
@testable import LoomUI
import LoomCompiler

final class PageTests: XCTestCase, PageEvents {
    var readyCount = 0
    var actions: [(String, [LoomApp.Value])] = []
    var requests: [Request] = [], cancellations: [Request] = []
    var tickets: [Ticket] = [], releases: [Ticket] = []
    var failures: [PageFailure] = []
    var slices: [(String, RowID?, Int)] = []
    var view: LoomChromePage!
    var onCall: ((Page) -> Void)?

    func ready(_ page: Page) { readyCount += 1 }
    func action(_ page: Page, name: String, arguments: [LoomApp.Value]) { actions.append((name, arguments)) }
    func needRows(_ page: Page, list: String, after: RowID?, limit: Int) { slices.append((list, after, limit)) }
    func call(_ page: Page, request: Request, library: String, function: String, arguments: [LoomApp.Value]) {
        XCTAssertFalse(view.rowSession!.answering)
        requests.append(request)
        onCall?(page)
    }
    func cancel(_ page: Page, request: Request) { XCTAssertFalse(view.rowSession!.answering); cancellations.append(request) }
    func mediaNeeded(_ page: Page, ticket: Ticket, source: String, request: MediaRequest) { tickets.append(ticket) }
    func mediaReleased(_ page: Page, ticket: Ticket) { releases.append(ticket) }
    func failed(_ page: Page, failure: PageFailure) { failures.append(failure) }

    private func start(_ source: String, _ values: [String: LoomApp.Value] = [:], libraries: LoomLibraries = .standard, trust: LoomTrust = .app) throws -> Page {
        let document = try LoomCompiler.compile(source, libraries: libraries, trust: .app)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = libraries
        let destination = LoomPlatformView.destination(id: "test", document: document, context: context,
                                               frame: CGRect(x: 0, y: 0, width: 300, height: 240), trust: trust,
                                               mediaVersion: { _ in 7 }) { (view: LoomPlatformView) in self.view = view as? LoomChromePage }
        return try LoomApp.open(document: "test", in: destination, values: values, environment: .init(), events: self)
    }

    func testSettingSkinMotionRequiresThisPagesOwnScreenStack() throws {
        let page = try start("state navigation = nil\nstate reserved = nil\nstate tokens = nil\nSpacer()")
        XCTAssertNotNil(page.session?.request(["navigation", "open", 1, 65, 1, 0.4, false]))
        let other = try start("Spacer()")
        defer { page.close(); other.close() }
        fails(.invalid, try other.set(.section(duration: nil)))
        try page.set(.section(duration: 0.24, shift: 100, curve: "easeOutCirc"))
        try page.set(.header(duration: 0.15, curve: "linear"))
        fails(.invalid, try page.set(.header(duration: 0.3, curve: "not-a-curve")))
        try page.set(.header(duration: nil))
        try page.set(.section(duration: nil))
    }

    private func drain() {
        let done = expectation(description: "window queue")
        DispatchQueue.main.async { done.fulfill() }
        wait(for: [done], timeout: 1)
    }

    private func fails(_ reason: PageFailure.Reason, _ body: @autoclosure () throws -> Void, line: UInt = #line) {
        XCTAssertThrowsError(try body(), line: line) { XCTAssertEqual(($0 as? PageFailure)?.reason, reason, line: line) }
    }

    #if os(Windows) || os(Linux)
    func testClosingAnAutomaticDestinationRemovesItsView() throws {
        let window = LoomPlatformWindow(size: CGSize(width: 300, height: 240))
        let parent = LoomPlatformView(frame: window.root.bounds)
        window.root.addSubview(parent)
        let document = try LoomCompiler.compile("Spacer()")
        let context = LoomUIContext(theme: .light, localize: { $0 })
        for target in [window.root, parent] {
            let destination = LoomView.destination(id: "test", document: document, context: context, frame: parent.bounds,
                                                   trust: .app, over: window, covering: target === parent ? parent : nil) { (_: LoomView) in }
            let previous = target.subviews
            let page = try LoomApp.open(document: "test", in: destination, values: [:], environment: .init(), events: self)
            XCTAssertTrue(target.subviews.last is LoomView)
            page.close()
            XCTAssertEqual(target.subviews, previous)
            if target === parent {
                parent.removeFromSuperview()
                let detached = LoomView.destination(id: "test", document: document, context: context, frame: parent.bounds,
                                                     trust: .app, over: window, covering: parent) { (_: LoomView) in XCTFail() }
                fails(.unavailable, _ = try LoomApp.open(document: "test", in: detached, values: [:], environment: .init(), events: self))
            }
        }
    }
    #endif

    func testOpenSetActionAndClose() throws {
        let encoded: LoomApp.Value = .record(["\0bytes": .string("AH//")])
        let page = try start("""
            state first = 0
            state second = false
            on show() { emit("show", first, second) }
            Text("ready")
            """, ["first": .int(8)])
        drain()
        XCTAssertEqual(readyCount, 1)
        XCTAssertEqual(view.value(of: "first"), .int(8))
        let revision = view.rowSession!.changeCount
        try page.set(["first": encoded, "second": .null])
        XCTAssertEqual(view.rowSession!.changeCount, revision + 1)
        XCTAssertTrue(view.handle("show"))
        XCTAssertEqual(actions.first?.0, "show")
        XCTAssertEqual(actions.first?.1, [encoded, .null])
        fails(.missing, try page.set(["first": .int(1), "unknown": .null]))
        fails(.invalid, try page.set(["first": .double(.infinity)]))
        fails(.resourceLimit, try page.set(["first": .string(String(repeating: "a", count: 1048577))]))
        XCTAssertTrue(view.handle("show"))
        XCTAssertEqual(actions.last?.1, actions.first?.1)
        XCTAssertEqual(readyCount, 1)
        let reserved = LoomShapeBuilder(["\0bytes", "\0\0bytes"]).make([.string("AQ=="), .int(Int.max)])
        try page.set(["first": reserved, "second": .list([.record(["\0bytes": .string("")]), .int(Int.min)])])
        fails(.resourceLimit, try page.set(["first": .spans(.init(plain: String(repeating: "a", count: 1048577)))]))
        XCTAssertThrowsError(try start("state first = 0\nText(\"ready\")", ["first": .double(.infinity)]))
        view.handle("show")
        XCTAssertEqual(actions.last?.1, [reserved, .list([.record(["\0bytes": .string("")]), .int(Int.min)])])
        page.close()
        page.close()
        fails(.stale, try page.set([:]))
        fails(.stale, try page.set(.header(duration: nil)))
        fails(.stale, try page.update(.init()))
        fails(.stale, try page.replaceRows("rows", after: nil, removing: [], inserting: []))
    }

    func testOrderedRowsAndCoalescedDemand() throws {
        let page = try start("""
            state rows = []
            state sections = ["width": 320, "rest": []]
            on page() { emit("needRows", "sections.rest", nil, 24) }
            on tail() { emit("needRows", "sections.rest", "a", 24) }
            on more() { emit("needRows", "rows", nil, 10) }
            on show() { emit("keys", rows) }
            Text("\\(count(rows))")
            """)
        defer { page.close() }
        func rows(_ keys: [String]) -> [Row] { keys.map { Row(key: $0, value: .string($0)) } }
        view.handle("more")
        view.handle("more")
        XCTAssertEqual(slices.count, 1)
        try page.replaceRows("rows", after: nil, removing: [], inserting: rows(["a", "b", "c", "d"]))
        view.handle("more")
        XCTAssertEqual(slices.count, 2)
        try page.replaceRows("rows", after: nil, removing: [], inserting: [])
        view.handle("more")
        XCTAssertEqual(slices.count, 3)
        try page.replaceRows("rows", after: "b", removing: ["a", "d"], inserting: rows(["x", "y"]))
        fails(.ambiguous, try page.replaceRows("rows", after: nil, removing: ["b"], inserting: rows(["q", "q"])))
        fails(.ambiguous, try page.replaceRows("rows", after: nil, removing: ["b"], inserting: rows(["x"])))
        fails(.stale, try page.replaceRows("rows", after: "a", removing: ["c"], inserting: []))
        fails(.stale, try page.replaceRows("rows", after: nil, removing: ["c", "a"], inserting: []))
        fails(.ambiguous, try page.replaceRows("rows", after: nil, removing: ["c", "c"], inserting: []))
        XCTAssertEqual(view.value(of: "rows"), .list(["b", "x", "y", "c"].map { .record(["id": .string($0), "value": .string($0)]) }))
        let row = Row(key: "a", value: ["id": "a", "title": "one"])
        view.handle("page")
        view.handle("page")
        fails(.invalid, try page.replaceRows("sections.rest", after: nil, removing: [], inserting: [Row(key: "wrong", value: row.value)]))
        try page.replaceRows("sections.rest", after: nil, removing: [], inserting: [row])
        XCTAssertEqual(view.value(of: "sections"), ["width": 320, "rest": [row.value]])
        let edits: [Row] = [.insert(at: 1, record: ["id": "b"]), .move(key: "b", to: 0, from: 1), .patch(key: "a", fields: ["title": "two"], at: 1)]
        fails(.stale, try page.replaceRows("sections.rest", after: "a", removing: [], inserting: edits))
        view.handle("tail")
        try page.replaceRows("sections.rest", after: "a", removing: [], inserting: edits)
        XCTAssertEqual(view.value(of: "sections"), ["width": 320, "rest": [["id": "b"], ["id": "a", "title": "two"]]])
        fails(.stale, try page.replaceRows("sections.rest", after: "a", removing: [], inserting: edits))
        view.handle("page")
        try page.set(["sections": ["rest": []]])
        view.handle("page")
        XCTAssertEqual(slices.filter { $0.0 == "sections.rest" && $0.1 == nil }.count, 3)
    }

    private var library: LoomLibraries {
        LoomLibraries([LoomLibrary(name: "api", summary: "", functions: [
            LoomFunction("load", ["key"], kind: .action, access: .app, summary: ""),
            LoomFunction("load", ["key"], kind: .async, access: .app, summary: ""),
            LoomFunction("observe", ["key"], kind: .source, summary: "")
        ])])
    }

    private let effect = """
        import api
        state answer = 1
        on go() { let v = await api.load(0); answer = v }
        Text("effect")
        """

    func testReplyOnceAndOnlyToOrigin() throws {
        let page = try start(effect, libraries: library)
        view.handle("go")
        let original = view
        let request = try XCTUnwrap(requests.first)
        let other = try start(effect, libraries: library)
        fails(.stale, try other.reply(to: request, result: .success(.null)))
        try page.reply(to: request, result: .success(.bool(false)))
        fails(.stale, try page.reply(to: request, result: .success(.bool(true))))
        drain()
        XCTAssertEqual(original?.value(of: "answer"), .bool(false))
        page.close()
        other.close()
        XCTAssertTrue(cancellations.isEmpty)
        XCTAssertThrowsError(try start(effect, libraries: library, trust: .untrusted)) { XCTAssertEqual(($0 as? PageFailure)?.reason, .refused) }
    }

    func testCloseInsideLibraryCall() throws {
        let page = try start(effect, libraries: library)
        onCall = { $0.close() }
        view.handle("go")
        page.close()
        let request = try XCTUnwrap(requests.first)
        XCTAssertTrue(cancellations.first === request)
        XCTAssertEqual(cancellations.count, 1)
        fails(.stale, try page.reply(to: request, result: .success(.int(0))))
    }

    func testCloseDuringInitialSource() throws {
        onCall = { $0.close() }
        let page = try start(stream, libraries: library)
        drain()
        XCTAssertEqual(readyCount, 0)
        XCTAssertEqual(cancellations.count, 1)
        fails(.stale, try page.reply(to: XCTUnwrap(requests.first), result: .success(.null)))
    }

    func testCloseWhileRustIsReading() throws {
        let local = LoomLibraries([LoomLibrary(name: "read", summary: "", functions: [LoomFunction("local", ["n"], summary: "")])])
        var active: Page?, reads = 0
        local.implement("read.local") { args in
            if let active {
                reads += 1
                do {
                    try active.set(["result": .int(9)])
                    XCTFail("Reentrant write")
                } catch { XCTAssertEqual((error as? PageFailure)?.reason, .busy) }
                active.close()
                XCTAssertTrue(self.cancellations.isEmpty)
            }
            return args[0]
        }
        let page = try start("""
            import read
            import api
            state result = 0
            state live = "" from api.observe("a")
            on go() { result = read.local(result); emit("late") }
            Text(live)
            """, libraries: library.merged(with: local))
        active = page
        XCTAssertEqual(requests.count, 1)
        view.handle("go")
        drain()
        XCTAssertEqual(reads, 1)
        XCTAssertTrue(actions.isEmpty)
        XCTAssertEqual(cancellations.count, 1)
        fails(.stale, try page.reply(to: XCTUnwrap(requests.first), result: .success(.null)))
        active = nil
    }

    #if !LOOM_PORTABLE
    func testDirectPagesRequireAppTrust() throws {
        let document = try LoomCompiler.compile("Text(\"test\")")
        for trust in [LoomTrust.app, .user, .untrusted] {
            let host = LoomApplicationPage(id: "test", document: document, context: .init(theme: .light, localize: { $0 }), initialState: [:], frame: .zero, trust: trust)
            XCTAssertEqual(host.platformView != nil, trust == .app)
            XCTAssertEqual(host.page != nil, trust == .app)
        }
    }
    #endif

    func testCloseBeforePresentation() throws {
        let doc = try LoomCompiler.compile("Text(\"test\")")
        let destination = Destination { page, _, _, _ in
            #if LOOM_PORTABLE
            self.view = LoomView(document: doc, context: .init(theme: .light, localize: { $0 }), initialState: [:], frame: CGRect(x: 0, y: 0, width: 100, height: 100), trust: .app, startsSources: false, rendersInitially: false)
            #else
            self.view = LoomMacPageView(page: page, document: doc, context: .init(theme: .light, localize: { $0 }), values: [:], frame: CGRect(x: 0, y: 0, width: 100, height: 100), images: nil)
            #endif
            try page.attach(self.view.rowSession!)
        }
        let page = try LoomApp.open(document: "pending", in: destination, values: [:], environment: .init(), events: self)
        page.close()
        view.updateNow()
        drain()
        XCTAssertEqual(readyCount, 0)
    }

    private func host(_ bindings: LoomLibraries) throws -> LoomApplicationPage {
        let doc = try LoomCompiler.compile("""
            import api
            state key = 1
            state answer = nil
            on go() { api.load(1); try { answer = await api.load(2) } catch problem { answer = problem } }
            state live = 0 from api.observe(key)
            on show() { emit("value", live) }
            on load() { emit("needRows", "live", nil, 8) }
            Text("test")
            """, libraries: bindings, trust: .app)
        var context = LoomUIContext(theme: .light, localize: { _ in "a" })
        context.libraries = bindings
        return LoomApplicationPage(id: "test", document: doc, context: context, initialState: ["key": .int(3)], frame: CGRect(x: 0, y: 0, width: 200, height: 100), trust: .app, events: self, mountsPlatformView: false)
    }

    func testTypedHostRetainsBindings() throws {
        let bindings = library
        var stopped = 0
        bindings.implementSource("api.observe") { (args, _: LoomApp.LoomCall, publish) in
            publish(args[0])
            return { stopped += 1 }
        }
        let host = try host(bindings)
        var seen: [LoomApp.Value] = [], demands: [[LoomApp.Value]] = []
        host.onEvent = { name, args in if name == "needRows" { demands.append(args) } else { seen += args } }
        host.startSources()
        host.platformView.updateNow()
        host.handle("show")
        let page = try XCTUnwrap(host.page)
        try page.set(["key": .int(4)])
        host.handle("show")
        XCTAssertEqual(seen, [.int(3), .int(4)])
        host.handle("load")
        host.handle("load")
        XCTAssertEqual(demands, [[.string("live"), .null, .int(8)]])
        page.close()
        page.close()
        XCTAssertEqual(stopped, 2)
    }

    func testSharedHostDeliversTypedRequestsAndCancelsOnlyLiveCalls() throws {
        var host: LoomApplicationPage! = try self.host(library)
        view = try XCTUnwrap(host.platformView as? LoomChromePage)
        let page = try XCTUnwrap(host.page)
        host.startSources()
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = library
        host.update(context: context)
        host.reload(context: context, document: view.rowSession!.document)
        try page.update(.init(language: "ar"))
        let source = try XCTUnwrap(requests.first)
        try page.reply(to: source, result: .success(1))
        try page.reply(to: source, result: .success(2))
        XCTAssertEqual(view.value(of: "live"), .int(2))
        XCTAssertTrue(host.handle("go"))
        XCTAssertEqual(requests.map(\.kind), [.source, .action, .async])
        let load = try XCTUnwrap(requests.last), problem: LoomApp.Value = ["message": "denied", "id": 2]
        fails(.invalid, try page.reply(to: load, result: .failure(PageFailure(.invalid, .call, value: .double(.nan)))))
        try page.reply(to: load, result: .failure(PageFailure(.refused, .call, value: problem)))
        drain()
        XCTAssertEqual(view.value(of: "answer"), problem)
        fails(.stale, try page.reply(to: load, result: .success(.null)))
        XCTAssertTrue(host.handle("go"))
        let pending = try XCTUnwrap(requests.last)
        host.reload(context: context, document: try LoomCompiler.compile(effect, libraries: library, trust: .app))
        XCTAssertEqual(cancellations.count, 2)
        XCTAssertEqual(Set(cancellations.map(ObjectIdentifier.init)), Set([source, pending].map(ObjectIdentifier.init)))
        fails(.stale, try page.reply(to: pending, result: .success(.null)))
        fails(.stale, try XCTUnwrap(host.page).reply(to: source, result: .success(3)))
        fails(.stale, try page.set(["key": 9]))
        XCTAssertTrue(host.handle("go"))
        host = nil
        XCTAssertEqual(cancellations.count, 3)
        XCTAssertTrue(cancellations.last === requests.last)
    }

    private let stream = """
        import api
        state key = "a"
        state result = "" from api.observe(key)
        Text(result)
        """

    func testSourceRetiresOnArgumentChange() throws {
        let page = try start(stream, libraries: library)
        let first = try XCTUnwrap(requests.first)
        try page.set(["key": .string("b")])
        XCTAssertTrue(cancellations.first === first)
        fails(.stale, try page.reply(to: first, result: .success(.null)))
        try page.reply(to: XCTUnwrap(requests.last), result: .success(.string("next")))
        XCTAssertEqual(view.value(of: "result"), .string("next"))
        page.close()
        XCTAssertEqual(cancellations.count, 2)
    }

    func testMediaAndFailure() throws {
        let page = try start("Text(\"page\")")
        var delivered = 0
        let source = try XCTUnwrap(view.images)
        func load() -> LoomImageRequest? {
            source.loadImage("media", size: CGSize(width: 1, height: 1), scale: 1) { image, _ in if image != nil { delivered += 1 } }
        }
        let first = load(), second = load(), third = load()
        drain()
        XCTAssertEqual(tickets.count, 3)
        XCTAssertEqual(readyCount, 0)
        let good = Media(width: 1, height: 1, stride: 4, format: .premultipliedBGRA8, version: 7, pixels: Data([1, 2, 3, 255]))
        let ticket = try XCTUnwrap(tickets.first)
        let outdated = Media(width: 1, height: 1, stride: 4, format: .premultipliedBGRA8, version: 6, pixels: good.pixels)
        fails(.stale, try page.deliver(ticket, result: .success(outdated)))
        try page.deliver(ticket, result: .success(good))
        XCTAssertEqual(delivered, 1)
        fails(.stale, try page.deliver(ticket, result: .success(good)))
        first?.cancel()
        XCTAssertTrue(releases.first === ticket)
        let failed = try XCTUnwrap(tickets.dropFirst().first)
        try page.deliver(failed, result: .failure(.init(.unavailable, .deliver)))
        XCTAssertTrue(failures.first?.ticket === failed)
        let invalid = Media(width: 1, height: 1, stride: Int.max, format: .premultipliedBGRA8, version: 7, pixels: Data())
        let last = try XCTUnwrap(tickets.last)
        fails(.invalid, try page.deliver(last, result: .success(invalid)))
        XCTAssertEqual(failures.count, 2)
        XCTAssertEqual(failures.first?.retry, .whenAvailable)
        XCTAssertEqual(readyCount, 0)
        second?.cancel()
        third?.cancel()
        XCTAssertEqual(readyCount, 1)
        let pending = load()
        drain()
        let outstanding = try XCTUnwrap(tickets.last)
        page.close()
        pending?.cancel()
        fails(.stale, try page.deliver(outstanding, result: .success(good)))
        fails(.stale, try page.deliver(last, result: .success(good)))
        XCTAssertEqual(releases.count, 4)
    }

    func testAssetsByNameAndFilledText() {
        final class Assets: LoomApp.LoomModelAssetSource, LoomApp.LoomAudioAssetSource {
            let modelAssetScope = "test", audioAssetScope = "test"
            func modelPayloadData(named name: String) -> Data? { name == "cube" ? Data([1]) : nil }
            func audioPayloadData(named name: String) -> Data? { name == "chime" ? Data([2]) : nil }
        }
        let assets = Assets()
        var sounds: [Data?] = []
        for name in ["chime", "cube"] { assets.loadAudioPayload(named: name) { sounds.append($0) } }
        XCTAssertEqual(sounds, [Data([2]), nil])
        XCTAssertEqual(["cube", "chime"].map(assets.modelPayloadData), [Data([1]), nil])
        XCTAssertEqual([["1", "2"], ["1"], ["1", "2", "3"]].map { LoomApp.LoomText.fill("%@ of %@", $0) }, ["1 of 2", "1 of %@", "1 of 2"])
    }

    func testEnvironment() throws {
        _ = (LoomColor.clear, LoomColorSpace(name: LoomColorSpace.sRGB), LoomFont.named("Helvetica", size: 1), LoomFontWeight.regular, [any LoomHost]())
        _ = (ColorRef.self, LoomClusterLine.self, LoomListOp.self, LoomLocaleFormatters.self, LoomParsedSpans.self, LoomShapedLine.self, LoomTraceClock.self)
        let page = try start("Text(env.reduceMotion ? \"still\" : \"moving\")")
        defer { page.close() }
        let size = try XCTUnwrap(view.theme.fontSizes.first)
        let environment = LoomApp.Environment(palette: ["ink": 0x123456ff], language: "ar", direction: .rightToLeft, typeScale: 1.5, reducedMotion: true)
        try page.update(environment)
        try page.update(environment)
        XCTAssertEqual(view.theme.fontSizes[size.key]?.0, size.value.0 * 1.5)
        XCTAssertNotNil(view.theme.colors["ink"])
        XCTAssertEqual(view.value(of: "env.reduceMotion"), .bool(true))
        XCTAssertEqual(view.userInterfaceLayoutDirection, .rightToLeft)
        fails(.invalid, try page.update(.init(typeScale: 0)))
    }
}
