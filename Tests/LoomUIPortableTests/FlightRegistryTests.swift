import Foundation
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
    func testALaunchNeedsASize() {
        var launch = LoomFlightLaunch(id: "send", frame: CGRect(x: 0, y: 0, width: 10, height: 10))
        XCTAssertTrue(launch.isVisible)
        launch.frame.size.height = 0
        XCTAssertFalse(launch.isVisible)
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
