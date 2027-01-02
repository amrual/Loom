import Foundation
import LoomBridge
import LoomApp; import LoomCompiler
@testable import LoomCore
#if LOOM_PORTABLE
import LoomNavigation
@_spi(LoomDesktop) @testable import LoomUI
#else
@testable import LoomUI
#endif
import XCTest

final class FlightRegistryTests: XCTestCase {
    private let deck = LoomBridgeObject.open("flightDeck")!

    private func launch(_ id: String = "send") -> LoomFlightLaunch {
        LoomFlightLaunch(id: id, frame: CGRect(x: 0, y: 0, width: 10, height: 10))
    }

    private func start(_ launch: LoomFlightLaunch, remembering page: LoomRustSession? = nil) throws -> (serial: Int, wait: Double) {
        let pages = page?.handle.map { [Value.int(Int($0.id))] } ?? []
        var reply = try XCTUnwrap(deck.tell([.string("launch"), .double(7), .int(10), .string(launch.id),
            LoomDocumentModal.rectValue(launch.frame), .double(launch.cornerRadius), .double(launch.timeout),
            .bool(false), .bool(false), .null, .list(pages)]))
        return (Int(try XCTUnwrap(reply.integer(8))), try XCTUnwrap(reply.double()))
    }

    @discardableResult
    private func deliver(_ launch: LoomFlightLaunch, _ serial: Int, to page: LoomRustSession,
                         visible: CGRect = CGRect(x: 0, y: 0, width: 200, height: 300), shift: CGFloat = 0) -> [Double]? {
        func box(_ frame: CGRect) -> Value { LoomDocumentModal.rectValue(frame.offsetBy(dx: shift, dy: 2 * shift)) }
        let points: [Value] = launch.anchors.map { .list([.string($0), .double($1.x + shift), .double($1.y + 2 * shift)]) }
        var covers: [Double]?
        _ = page.accept([.string("flight"), .int(Int(deck.id)), .int(10), .int(serial), .double(7),
                         box(launch.frame), box(launch.snapshotFrame ?? launch.frame), .list(points), LoomDocumentModal.rectValue(visible)], reply: { reply in
            guard reply.byte() == 3 else { return }
            covers = reply.items(minimum: 24) { item in
                guard item.integer(8) != nil, item.double() != nil else { return nil }
                return item.double()
            }
            XCTAssertTrue(reply.isAtEnd)
        })
        return covers
    }

    private func page(_ layout: String) throws -> LoomRustSession {
        let document = try LoomCompiler.compile("state got = []\n" + layout)
        let page = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .app))
        XCTAssertTrue(page.render([200, 300, 7, 1, 1, 0, 1, 0], []))
        XCTAssertTrue(page.adoptFrames(page))
        return page
    }

    private func arrival(_ launch: LoomFlightLaunch) throws -> LoomRecord {
        let page = try page("""
        ZStack(alignment: .topLeading) { Rect().frame(width: 5, height: 5).flightTarget("send", hold: 0.5).onFlight { got = landing } }.fillWidth().fillHeight()
        """)
        let covers = try XCTUnwrap(deliver(launch, start(launch).serial, to: page, shift: 10))
        XCTAssertEqual(covers.map { 7 + $0 }, [9.5])
        return try LoomRecordFields(page.value(of: "got")).record
    }

    func testALaunchNeedsASizeAndWaitsAtLeastAMoment() throws {
        var launch = launch()
        XCTAssertTrue(launch.isVisible)
        XCTAssertEqual(try start(launch).wait, 1)
        launch.timeout = 0
        XCTAssertEqual(try start(launch).wait, 0.05)
        launch.frame.size.height = 0
        XCTAssertFalse(launch.isVisible)
    }

    func testAnArrivalMovesTheLaunchIntoTheDocument() throws {
        var launch = launch()
        launch.anchors = ["text": CGPoint(x: 1, y: 2)]
        launch.timeout = 2
        let first = try arrival(launch)
        let frame: Value = .record(["x": .double(10), "y": .double(20), "w": .double(10), "h": .double(10)])
        XCTAssertEqual(["x", "y", "w", "h"].map { first[$0]?.asDouble }, [10, 20, 10, 10])
        XCTAssertEqual(first["snapshot"], frame)
        let anchor = try LoomRecordFields(LoomRecordFields(first["anchors"])["text"])
        XCTAssertEqual([anchor["x"]?.asDouble, anchor["y"]?.asDouble], [11, 22])
        launch.snapshotFrame = CGRect(x: -1, y: -1, width: 12, height: 12)
        let snapshot = try LoomRecordFields(arrival(launch)["snapshot"])
        XCTAssertEqual(["x", "y", "w", "h"].map { snapshot[$0]?.asDouble }, [9, 19, 12, 12])
    }

    func testTheFrameInTheDocumentCountsScrollingAndSkipsTransparentParents() throws {
        let document = try LoomCompiler.compile("""
        ScrollView { VStack(spacing: 0) { Rect().frame(width: 50, height: 90) if true { Rect().frame(width: 50, height: 90).offset(x: 9).id("a") } } }.frame(width: 50, height: 60).margin(leading: 5, top: 7).id("scroll")
        """)
        let host = try XCTUnwrap(LoomHeadlessPage.open(document: document, lazy: false, trust: .app)), page = try XCTUnwrap(host.pageSession)
        XCTAssertTrue(page.render([100, 100, 7, 1, 1, 0, 1, 0], []))
        XCTAssertTrue(page.adoptFrames(host))
        let root = try XCTUnwrap(host.root)
        let a = try XCTUnwrap(root.descendant(id: "a")), scroll = try XCTUnwrap(root.style.id == "scroll" ? root : root.descendant(id: "scroll"))
        let top = a.layoutFrameInRoot
        scroll.scrollOffset.y = 30
        XCTAssertEqual(a.layoutFrameInRoot, top.offsetBy(dx: 0, dy: -30))
        XCTAssertEqual(top, CGRect(x: scroll.frame.minX, y: scroll.frame.minY + 90, width: 50, height: 90))
    }

    func testADropFadesAndScalesOnlyWhenAsked() {
        XCTAssertEqual(LoomFlightDrop.fade.tracks, [.init(keyPath: "opacity", to: 0, curve: LoomCurve(kind: .timing("easeInOut"), duration: 0.15, delay: 0))])
        let shrink = LoomFlightDrop.shrink(to: 0.1, duration: 0.3, fadeDuration: 0.18), spring = LoomCurve.Kind.spring(mass: 3, stiffness: 1000, damping: 500, springDuration: 0.5)
        XCTAssertEqual(shrink.tracks, [.init(keyPath: "opacity", to: 0, curve: LoomCurve(kind: spring, duration: 0.18, delay: 0)),
                                       .init(keyPath: "transform.scale", to: 0.1, curve: LoomCurve(kind: spring, duration: 0.3, delay: 0))])
        XCTAssertEqual(shrink.span, 0.3)
        XCTAssertEqual(LoomFlightDrop(fadeDuration: 0.4).span, 0.4, "the snapshot stays until its fade is over")
        XCTAssertEqual(LoomFlightDrop(duration: 0, fadeDuration: -1).tracks.map(\.curve.duration), [0.01])
    }

    func testTheSourceIsTheRootOrTheFirstRenderedMatch() throws {
        let page = try page("""
        VStack {
            Rect().frame(width: 10, height: 10).flightSource("send").hidden(true)
            Rect().frame(width: 10, height: 10).flightSource("send").id("first")
            Rect().frame(width: 10, height: 10).flightSource("send").id("second")
        }.flightSource("page")
        """)
        XCTAssertNotNil(page.handle)
        XCTAssertTrue(page.flightSource("page", in: page.root)?.0 === page.root)
        XCTAssertEqual(page.flightSource("send", in: page.root)?.0.style.id, "first")
        XCTAssertNil(page.flightSource("none", in: page.root))
    }

    func testOnlyNewWholeTargetsCatchAFlight() throws {
        let page = try page("""
        state fresh = false
        state top = 81
        state height = 20
        state removed = false
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 50, height: 20).flightTarget("send").id("old")
            if fresh {
                Rect().frame(width: 50, height: 20).flightTarget("send").onFlight { got.append("a") }
                if !removed { Rect().frame(width: 50, height: height).margin(top: top).flightTarget("send").onFlight { got.append("b") } }
                Rect().frame(width: 50, height: 20).hidden(true).flightTarget("send").onFlight { got.append("hidden") }
            }
            Rect().frame(width: 50, height: 20).flightTarget("other").onFlight { got.append("other") }
        }.fillWidth().fillHeight()
        """)
        let flight = launch()
        let visible = CGRect(x: 0, y: 0, width: 50, height: 100)
        let silent = try XCTUnwrap(deliver(flight, start(flight).serial, to: page, visible: visible))
        XCTAssertEqual(silent.count, 1)
        XCTAssertEqual(page.value(of: "got")?.asList, [])
        var attempts = try (0..<4).map { _ in try start(flight, remembering: page).serial }
        page.set("fresh", .bool(true))
        func caught() -> [Value]? {
            page.set("got", [])
            XCTAssertTrue(page.render([200, 300, 7, 1, 1, 0, 1, 0], []))
            deliver(flight, attempts.removeFirst(), to: page, visible: visible)
            return page.value(of: "got")?.asList
        }
        XCTAssertEqual(caught(), ["a", "b"])
        var known = try XCTUnwrap(page.handle?.observe([.string("flightKnown"), "send"]))
        XCTAssertNotNil(known.slice(4 * 8))
        XCTAssertTrue(known.isAtEnd)
        page.set("top", 82)
        XCTAssertEqual(caught(), [])
        page.set("top", 30)
        page.set("height", 0)
        XCTAssertEqual(caught(), [])
        page.set("removed", .bool(true))
        XCTAssertEqual(caught(), ["a"])
    }

    func testALandingDescribesTheFlightFromItsTarget() throws {
        var launch = launch()
        launch.cornerRadius = 6
        launch.frame = CGRect(x: 10, y: 200, width: 60, height: 20)
        launch.snapshotFrame = CGRect(x: 8, y: 198, width: 64, height: 24)
        launch.anchors = ["text": CGPoint(x: 20, y: 205)]
        let page = try page("""
        ZStack(alignment: .topLeading) {
            ZStack { Rect().frame(width: 40, height: 30).flightTarget("send", content: [4, 5, 20, 10]) }.frame(width: 40, height: 30).margin(leading: 100, top: 50).onFlight { got.append(landing) }
            Rect().frame(width: 40, height: 30).margin(leading: 100, top: 90).flightTarget("send").onFlight { got.append(landing) }
        }.fillWidth().fillHeight()
        """)
        try deliver(launch, start(launch).serial, to: page)
        let arrivals = try XCTUnwrap(page.value(of: "got")?.asList)
        XCTAssertEqual(arrivals.count, 2)
        func box(_ x: Double, _ y: Double, _ w: Double, _ h: Double) -> Value {
            .record(LoomRecord(["x": .double(x), "y": .double(y), "w": .double(w), "h": .double(h)]))
        }
        let landing = try LoomRecordFields(arrivals.last).record
        XCTAssertEqual(["x", "y", "w", "h", "since", "r", "tw", "th"].map { landing[$0]?.asDouble }, [-90, 110, 60, 20, 7, 6, 40, 30])
        XCTAssertEqual(landing["anchors"], .record(LoomRecord(["text": .record(LoomRecord(["x": .double(-80), "y": .double(115)]))])))
        XCTAssertEqual(landing["ghost"], .null)
        XCTAssertEqual(landing["snapshot"], box(-92, 108, 64, 24))
        XCTAssertEqual(landing["content"], box(0, 0, 40, 30))
        XCTAssertEqual(landing["union"], box(0, -35, 40, 65))
        XCTAssertEqual(landing["count"], .int(2))
        XCTAssertEqual(landing["index"], .int(1))
        XCTAssertEqual(landing["id"], .string("send"))
        XCTAssertEqual(try LoomRecordFields(arrivals.first)["content"], box(4, 5, 20, 10))
    }

    func testPrepareValidatesSourceVisibilityAndFrame() throws {
        let page = try page("""
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 20, height: 10).hidden(true).flightSource("send")
            Rect().frame(width: 20, height: 10).margin(leading: 4, top: 6).flightSource("send").id("shown")
            Rect().frame(width: 0, height: 10).flightSource("empty")
            Rect().frame(width: 20, height: 10).flightTarget("receive").onFlight { got.append("row") }
            Rect().frame(width: 20, height: 10).flightTarget("receive")
        }.fillWidth().fillHeight()
        """)
        let prepared = try XCTUnwrap(page.flightSource("send", in: page.root))
        XCTAssertEqual(prepared.0.style.id, "shown")
        XCTAssertEqual(prepared.1, CGRect(x: 4, y: 6, width: 20, height: 10))
        XCTAssertNil(page.flightSource("empty", in: page.root))
        XCTAssertNil(page.flightSource("missing", in: page.root))
        let flight = launch("receive")
        let holds = try XCTUnwrap(deliver(flight, start(flight).serial, to: page))
        XCTAssertEqual(holds.count, 2)
        XCTAssertEqual(page.value(of: "got")?.asList, ["row"])
    }

    #if LOOM_PORTABLE
    private final class Host: LoomFlightHost {
        var launched: [(launch: LoomFlightLaunch, known: [LoomFlightWeakElement], conceals: Element?)] = []
        var cancelled: [(id: String, animated: Bool)] = []
        var pending: Set<String> = []
        var landing: Set<String> = []

        func launch(_ launch: LoomFlightLaunch) -> Bool {
            self.launch(launch, known: [], concealsElement: nil)
        }

        func launch(_ launch: LoomFlightLaunch, known: [LoomFlightWeakElement], concealsElement: Element?) -> Bool {
            launched.append((launch, known, concealsElement))
            pending.insert(launch.id)
            return true
        }

        func cancel(_ id: String, animated: Bool) {
            cancelled.append((id, animated))
            pending.remove(id)
            landing.remove(id)
        }

        func isPending(_ id: String) -> Bool { pending.contains(id) }
        func isLanding(_ id: String) -> Bool { landing.contains(id) }
    }

    func testPortableLoomViewLaunchesFlightWithKnownTargetsReduceMotionAndNotifications() throws {
        let previousHost = LoomFlights.host
        let previousReduceMotion = LoomFlights.reduceMotion
        let previousOverride = LoomStandardLibrary.reduceMotionOverride
        defer {
            LoomFlights.host = previousHost
            LoomFlights.reduceMotion = previousReduceMotion
            LoomStandardLibrary.reduceMotionOverride = previousOverride
        }
        LoomStandardLibrary.reduceMotionOverride = false
        LoomFlights.reduceMotion = { false }
        let host = Host()
        LoomFlights.host = { _ in host }
        XCTAssertEqual(LoomFlights.ghostPrefix, "loom.flight:")
        let viewWindow = LoomViewWindow(size: CGSize(width: 400, height: 400))
        let context = LoomUIContext(theme: .light, localize: { $0 })
        let input = LoomView(document: try LoomCompiler.compile("""
        ZStack(alignment: .topLeading) {
            Rect().cornerRadius(12).frame(width: 200, height: 40).margin(leading: 20, top: 10).flightSource("send").id("field")
        }.frame(width: 400, height: 60)
        """), context: context, frame: CGRect(x: 10, y: 15, width: 400, height: 60), trust: .app)
        let list = LoomView(document: try LoomCompiler.compile("""
        VStack { Rect().frame(width: 100, height: 30).flightTarget("send").id("existing") }.frame(width: 400, height: 200)
        """), context: context, frame: CGRect(x: 0, y: 100, width: 400, height: 200), trust: .app, layoutDirection: .leftToRight)
        viewWindow.root.addSubview(input)
        viewWindow.root.addSubview(list)
        XCTAssertTrue(LoomView.flightViews(in: viewWindow).contains { $0 === list })
        input.updateNow()
        list.updateNow()
        let source = try XCTUnwrap(input.element(id: "field"))
        let existing = try XCTUnwrap(list.element(id: "existing"))
        XCTAssertTrue(input.launchFlight("send", anchors: ["text": CGPoint(x: 5, y: 6)], conceals: true))
        let recorded = try XCTUnwrap(host.launched.last)
        XCTAssertEqual(recorded.launch.frame, CGRect(x: 30, y: 25, width: 200, height: 40))
        XCTAssertEqual(recorded.launch.cornerRadius, 12)
        XCTAssertEqual(recorded.launch.anchors, ["text": CGPoint(x: 15, y: 21)])
        XCTAssertTrue(recorded.conceals === source)
        XCTAssertEqual(recorded.known.count, 1)
        XCTAssertTrue(recorded.known.first?.element === existing)
        XCTAssertTrue(LoomFlights.isActive("send", in: viewWindow))
        LoomFlights.reduceMotion = { true }
        XCTAssertFalse(input.launchFlight("send"))
        XCTAssertFalse(LoomFlights.isActive("send", in: viewWindow))
        final class Counter: @unchecked Sendable { var value = 0 }
        let notified = Counter()
        let token = NotificationCenter.default.addObserver(forName: LoomFlights.didChangeNotification, object: nil, queue: nil) { _ in notified.value += 1 }
        defer { NotificationCenter.default.removeObserver(token) }
        LoomFlights.notifyChanged()
        XCTAssertEqual(notified.value, 1)
    }

    func testParabolaOverlayAcceptsHostWindowAndReportsCancellation() {
        let window: LoomHostWindow = LoomViewWindow(size: CGSize(width: 200, height: 200))
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 20, height: 20))
        var ended: [Bool] = []
        let overlay = LoomParabola.animate(layer, fromPoint: CGPoint(x: 20, y: 100), toPoint: CGPoint(x: 120, y: 100), in: window, completion: { ended.append($0) }, duration: 1)
        XCTAssertNotNil(overlay.superview)
        layer.removeAllAnimations()
        XCTAssertEqual(ended, [false])
        XCTAssertNil(overlay.superview)
    }
    #endif
}
