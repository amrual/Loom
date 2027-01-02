import AppKit
@testable import LoomCoreAnimationCA
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class OverlayTests: LoomUITestCase {
    private func presenter(trust: LoomTrust = .app) throws -> (LoomMacPageView, NSView) {
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
        window.contentView = root
        windows.append(window)
        let grid = try openPage("""
        ScrollView { VStack { Rect().frame(width: 60, height: 60).margin(leading: 20, top: 30).id("tile") } }
        """, width: 200, height: 300, trust: trust)
        root.addSubview(grid)
        let card = NSView(frame: NSRect(x: 200, y: 0, width: 200, height: 300))
        root.addSubview(card)
        grid.updateNow()
        return (grid, card)
    }

    private func flight() throws -> Document {
        try LoomCompiler.compile("""
        state x = 0.0
        Rect().frame(width: 40, height: 40).offset(x: x).id("sticker")
        """)
    }

    func testAWindowOverlayDrawsAboveSiblingNativesWithoutTakingClicksAndClosesWithItsPresenter() throws {
        let (grid, card) = try presenter()
        let overlay = try XCTUnwrap(grid.presentWindowOverlay(try flight(), initialState: ["x": .double(10)]))
        let root = try XCTUnwrap(grid.window?.contentView)
        XCTAssertTrue(root.subviews.last === overlay.view)
        XCTAssertGreaterThan(try XCTUnwrap(root.subviews.firstIndex { $0 === overlay.view }), try XCTUnwrap(root.subviews.firstIndex { $0 === card }))
        XCTAssertEqual(overlay.view.frame, root.bounds)
        XCTAssertTrue(root.hitTest(NSPoint(x: 300, y: 150)) === card)
        XCTAssertEqual(overlay.view.runtime.value(of: "x"), .double(10))
        XCTAssertEqual(overlay.view.trust, .app)
        XCTAssertEqual(overlay.view.layer?.backgroundColor?.alpha ?? 0, 0)
        let tile = try XCTUnwrap(overlay.rect(ofElement: "tile", in: grid))
        XCTAssertEqual(tile.size, CGSize(width: 60, height: 60))
        XCTAssertEqual(grid.windowOverlays.count, 1)
        grid.removeFromSuperview()
        XCTAssertNil(overlay.view.superview)
        XCTAssertTrue(overlay.isClosed)
        XCTAssertTrue(grid.windowOverlays.isEmpty)
    }

    func testAnOverlayNeverRunsAboveItsPresentersTrust() throws {
        let (grid, _) = try presenter(trust: .user)
        XCTAssertEqual(grid.presentWindowOverlay(try flight(), trust: .app)?.view.trust, .user)
    }

    func testADirectPagePresentsAnOverlayThatClosesWhenThePageLeavesItsWindow() throws {
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 400, height: 300))
        windows.append(window)
        let document = try LoomCompiler.compile(#"VStack { Button("Go").id("tile").onTap { emit("go") } }"#)
        let app = LoomApplicationPage(id: "overlay", document: document, context: LoomUIContext(theme: .light, localize: { $0 }), initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 200, height: 300), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        XCTAssertNil(host.presentWindowOverlay(try flight()))
        window.contentView?.addSubview(host)
        host.updateNow()
        let overlay = try XCTUnwrap(host.presentWindowOverlay(try flight(), trust: .app))
        XCTAssertEqual(overlay.view.trust, .app)
        XCTAssertEqual(overlay.rect(ofElement: "tile", in: host)?.size, host.pageRect(id: "tile")?.size)
        var direct: [Bool] = []
        app.onEvent = { [weak host] _, _ in direct.append(host?.isHandlingDirectInput == true) }
        app.page?.emit("go", [])
        host.removeFromSuperview()
        XCTAssertTrue(overlay.isClosed)
        XCTAssertTrue(host.windowOverlays.isEmpty)
        XCTAssertEqual(direct, [false])
    }

    func testTheOverlayWindowIsClickThroughAndLendsLiveViewsBack() throws {
        let (grid, card) = try presenter()
        let frame = LoomOverlayWindow.spanning([NSRect(x: 10, y: 10, width: 50, height: 50), NSRect(x: 300, y: 200, width: 400, height: 300)])
        XCTAssertEqual(frame, NSRect(x: 10, y: 10, width: 690, height: 490))
        let overlay = try XCTUnwrap(LoomOverlayWindow(document: try flight(), screenFrame: frame, level: .floating))
        XCTAssertTrue(overlay.window.ignoresMouseEvents)
        XCTAssertFalse(overlay.window.isOpaque)
        XCTAssertEqual(overlay.window.level, .floating)
        overlay.view.updateNow()
        XCTAssertEqual(overlay.view.layer?.backgroundColor?.alpha ?? 0, 0)
        let contentWindow = keepWindow(frame: NSRect(x: 0, y: 0, width: 120, height: 90))
        let callContent = NSView(frame: NSRect(x: 0, y: 0, width: 120, height: 90))
        contentWindow.contentView = callContent
        overlay.borrow(callContent, at: NSRect(x: 0, y: 0, width: 60, height: 45))
        XCTAssertTrue(callContent.superview === overlay.view)
        XCTAssertFalse(contentWindow.contentView === callContent)
        let home = try XCTUnwrap(card.superview)
        overlay.borrow(card, at: NSRect(x: 5, y: 5, width: 100, height: 80))
        XCTAssertTrue(card.superview === overlay.view)
        XCTAssertEqual(card.frame, NSRect(x: 5, y: 5, width: 100, height: 80))
        overlay.close()
        XCTAssertTrue(contentWindow.contentView === callContent)
        XCTAssertTrue(card.superview === home)
        XCTAssertEqual(card.frame, NSRect(x: 200, y: 0, width: 200, height: 300))
        XCTAssertTrue(home.subviews.last === card)
        XCTAssertTrue(home.subviews.contains { $0 === grid })
    }

    func testSiblingsGivenBackInTheOrderTheyWereBorrowedKeepTheirOrder() throws {
        let (grid, card) = try presenter()
        let home = try XCTUnwrap(card.superview)
        let overlay = try XCTUnwrap(LoomOverlayWindow(document: try flight(), screenFrame: NSRect(x: 0, y: 0, width: 400, height: 300)))
        for views in [[grid, card], [card, grid]] {
            for view in views { overlay.borrow(view, at: view.frame) }
            for view in views { overlay.giveBack(view) }
            XCTAssertTrue(home.subviews.first === grid)
            XCTAssertTrue(home.subviews.last === card)
        }
        overlay.close()
    }

    func testASnapshotOfAForeignViewIsAnImageForTheOverlay() throws {
        let (grid, _) = try presenter()
        let image = try XCTUnwrap(LoomSnapshotImages.capture(grid, maximumPointSize: 72, scale: 2))
        XCTAssertEqual(image.width, 96)
        XCTAssertEqual(image.height, 144)
        let images = LoomSnapshotImages()
        images.set(image, for: "source")
        XCTAssertTrue(images.handles("source"))
        var delivered: CGImage?
        _ = images.loadImage("source", size: CGSize(width: 48, height: 72), scale: 2) { image, _ in delivered = image }
        XCTAssertTrue(delivered === image)
        XCTAssertFalse(images.handles("other"))
    }
}

final class FlightTests: LoomUITestCase {
    override func setUp() {
        super.setUp()
        hold(LoomFrameClock.assumeVisible, true) { LoomFrameClock.assumeVisible = $0 }
        LoomFlights.reduceMotion = { false }
    }

    override func tearDown() {
        for window in windows {
            for record in LoomFlights.pending where record.window === window { LoomFlights.drop(record, animated: false) }
            for landing in LoomFlights.landings where landing.record.window === window { LoomFlights.land(landing) }
        }
        super.tearDown()
        LoomStandardLibrary.reduceMotionOverride = nil
        LoomFlights.reduceMotion = LoomFlights.defaultReduceMotion
    }

    private lazy var window = keepWindow(frame: CGRect(x: 0, y: 0, width: 400, height: 400))

    private func view(_ source: String, frame: CGRect = CGRect(x: 0, y: 100, width: 400, height: 300)) throws -> LoomMacPageView {
        let page = try openPage(source, width: frame.width, height: frame.height, encoded: true)
        page.frame = frame
        try XCTUnwrap(window.contentView).addSubview(page)
        page.updateNow()
        return page
    }

    private func launch(_ input: LoomMacPageView, anchors: [String: CGPoint] = [:], parks: Bool = false, timeout: Double = 1) throws -> Bool {
        let frame = input.convert(try XCTUnwrap(input.pageRect(id: "field")), to: nil)
        let snapshot = try XCTUnwrap(input.snapshot(id: "field", scale: nil))
        return LoomFlights.launch(.init(id: "send", frame: frame, cornerRadius: 12, snapshot: snapshot, anchors: anchors, parks: parks, timeout: timeout), in: window)
    }

    private func landing(_ row: Element, in view: LoomMacPageView) -> LoomFlightLanding? {
        guard let id = view.read.elements.first(where: { $0.value === row })?.key else { return nil }
        return LoomFlights.landings.first { $0.page === view && $0.identity == id && $0.host.superview != nil }
    }

    private let composer = """
    ZStack(alignment: .topLeading) {
        Rect().fill(.accent).cornerRadius(12).frame(width: 200, height: 40).margin(leading: 20, top: 10).flightSource("send").id("field")
    }.frame(width: 400, height: 60)
    """

    private let history = """
    state rows = [1]
    state got = []
    VStack(alignment: .leading, spacing: 10) {
        for k in rows key k {
            Rect().fill(.card).frame(width: 120 + k * 10, height: 30).margin(leading: 200)
                .flightTarget("send", hold: 0.2)
                .onFlight { got = got + [mergeRecord(landing, ["k": k])] }
                .id("row\\(k)")
        }
    }.frame(width: 400, height: 300, alignment: .topLeading)
    """

    private func landings(_ view: LoomMacPageView) -> [LoomRecord] {
        guard case let .list(items)? = view.runtime.value(of: "got") else { return [] }
        return items.compactMap { if case let .record(r) = $0 { return r } else { return nil } }
    }

    func testNewTargetInAnotherDocumentCatchesTheFlightWithSourceGeometry() throws {
        let list = try view(history)
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60))

        XCTAssertTrue(try launch(input, anchors: ["text": input.convert(CGPoint(x: 30, y: 35), to: nil)]))
        XCTAssertTrue(LoomFlights.isPending("send", in: window))

        list.updateNow()
        XCTAssertTrue(landings(list).isEmpty, "a target present at launch is not a new arrival")

        set(list, "rows", .list([.int(1), .int(2)]))

        let got = landings(list)
        XCTAssertEqual(got.count, 1)
        let landing = try XCTUnwrap(got.first)
        XCTAssertEqual(landing["k"]?.asInt, 2)
        let row = try XCTUnwrap(list.element(id: "row2"))
        let rowFrame = list.rect(of: row)
        let sourceInList = list.convert(input.convert(CGRect(x: 20, y: 10, width: 200, height: 40), to: nil), from: nil)
        XCTAssertEqual(landing["x"]?.asDouble ?? .nan, Double(sourceInList.minX - rowFrame.minX), accuracy: 0.01)
        XCTAssertEqual(landing["y"]?.asDouble ?? .nan, Double(sourceInList.minY - rowFrame.minY), accuracy: 0.01)
        XCTAssertEqual(landing["w"]?.asDouble, 200)
        XCTAssertEqual(landing["h"]?.asDouble, 40)
        XCTAssertEqual(landing["r"]?.asDouble, 12)
        XCTAssertEqual(landing["tw"]?.asDouble, Double(rowFrame.width))
        XCTAssertEqual(landing["count"]?.asInt, 1)
        XCTAssertNotNil(landing["since"]?.asDouble)
        let ghost = try XCTUnwrap(landing["ghost"]?.asString)
        XCTAssertNotNil(LoomFlights.ghost(named: ghost))
        if case let .record(anchors)? = landing["anchors"], case let .record(text)? = anchors["text"] {
            XCTAssertEqual(text["x"]?.asDouble ?? .nan, Double(30 + input.frame.minX - list.frame.minX) - Double(rowFrame.minX), accuracy: 0.01)
        } else {
            XCTFail("anchors")
        }

        XCTAssertFalse(LoomFlights.isPending("send", in: window))
        XCTAssertTrue(LoomFlights.isLanding("send", in: window))
        XCTAssertNotNil(self.landing(row, in: list), "the target is lifted above the documents")
        let replacement = LoomFlightLaunch(id: "send", frame: input.frame, timeout: 0.05)
        XCTAssertTrue(LoomFlights.launch(replacement, in: window, keepingLandings: true))
        XCTAssertTrue(LoomFlights.launch(replacement, in: window, keepingLandings: true))
        XCTAssertNotNil(LoomFlights.ghost(named: ghost), "replacing a pending send must preserve the first receiver's overlay")

        awaitMain(after: 0.4)
        XCTAssertFalse(LoomFlights.isActive("send", in: window))
        XCTAssertFalse(try XCTUnwrap(list.attachmentLayers(id: "row2")).isEmpty, "the target goes back to its document")
        XCTAssertNil(LoomFlights.ghost(named: ghost))
    }

    func testUncaughtFlightDropsAfterTheTimeout() throws {
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60))
        XCTAssertTrue(try launch(input, parks: true, timeout: 0.1))
        XCTAssertEqual(LoomFlights.overlays[ObjectIdentifier(window)]?.layer?.sublayers?.count, 1, "the snapshot waits at the source")
        awaitMain(after: 0.2)
        XCTAssertFalse(LoomFlights.isPending("send", in: window))
    }

    func testRowArrivingAfterTheDeadlineCannotCatchBeforeTheTimeoutCallback() throws {
        let list = try view(history)
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60))
        XCTAssertTrue(try launch(input, timeout: 0.05))
        Thread.sleep(forTimeInterval: 0.08)
        set(list, "rows", .list([.int(1), .int(2)]))
        XCTAssertTrue(landings(list).isEmpty)
        XCTAssertFalse(LoomFlights.isActive("send", in: window))
    }

    func testCancelAndReduceMotion() throws {
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60))
        XCTAssertTrue(try launch(input))
        LoomFlights.cancel("send", in: window, animated: false)
        XCTAssertFalse(LoomFlights.isActive("send", in: window))
        LoomFlights.reduceMotion = { true }
        XCTAssertFalse(try launch(input))
        XCTAssertFalse(LoomFlights.launch(.init(id: "missing", frame: input.pageRect(id: "missing") ?? .zero), in: window))
        LoomFlights.reduceMotion = LoomFlights.defaultReduceMotion
        LoomStandardLibrary.reduceMotionOverride = true
        XCTAssertFalse(try launch(input))
        LoomStandardLibrary.reduceMotionOverride = false
        XCTAssertTrue(try launch(input))
    }

    func testGhostImageNameDrawsTheSnapshot() throws {
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60))
        XCTAssertTrue(try launch(input))
        let name = try XCTUnwrap(LoomFlights.pending.first?.ghost)
        let ghost = try view("""
        Image("\(name)").contentMode("stretch").frame(width: 100, height: 20).id("ghost")
        """, frame: NSRect(x: 0, y: 200, width: 100, height: 20))
        let image = ghost.attachmentLayers(id: "ghost").flatMap { $0.sublayers ?? [] }
        XCTAssertNotNil(image.first?.contents)
    }

    func testOnFlightOfAnAncestorRunsForATargetInside() throws {
        let list = try view("""
        state rows = [1]
        state got = []
        VStack(alignment: .leading) {
            for k in rows key k {
                HStack {
                    Rect().frame(width: 20, height: 20).flightTarget("send").id("button\\(k)")
                    Text("row")
                }.onFlight { got = got + [mergeRecord(landing, ["k": k])] }
            }
        }.frame(width: 400, height: 300, alignment: .topLeading)
        """)
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60))
        XCTAssertTrue(try launch(input))
        set(list, "rows", .list([.int(1), .int(2)]))
        XCTAssertEqual(landings(list).map { $0["k"]?.asInt }, [2])
        XCTAssertEqual(landings(list).first?["tw"]?.asDouble, 20)
        let button = try XCTUnwrap(list.element(id: "button2"))
        XCTAssertNotNil(landing(button, in: list))
    }

    private let plainRows = """
    state canLand = true
    state rows = [1]
    state got = []
    ZStack(alignment: .topLeading) {
        VStack(alignment: .leading, spacing: 0) {
            for k in rows key k {
                ZStack(alignment: .topLeading) {
                    ZStack(alignment: .topLeading) { Text("row \\(k)") }.frame(width: 120, height: 30).id("inner\\(k)")
                }.frame(height: 30).fillWidth()
                    .onFlight { got = got + [mergeRecord(landing, ["k": k])] }
                    .flightTarget(k == 2 ? (canLand ? "send" : "later") : "", hold: 0.2)
                    .id("row\\(k)")
            }
        }
    }.fillWidth().fillHeight()
    """

    func testARowThatDrawsNothingItselfCatchesTheFlight() throws {
        let list = try view(plainRows)
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60))
        XCTAssertTrue(try launch(input, parks: true))
        set(list, "rows", .list([.int(1), .int(2)]))
        XCTAssertEqual(landings(list).map { $0["k"]?.asInt }, [2])
        XCTAssertFalse(LoomFlights.isPending("send", in: window), "the parked snapshot goes when the row takes over")
        let row = try XCTUnwrap(list.element(id: "row2"))
        XCTAssertNotNil(self.landing(row, in: list))
    }

    func testALiftedRowDropsItsEntranceAndIsNotClipped() throws {
        let list = try view(plainRows)
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60))
        list.runtime.set("canLand", .bool(false))
        set(list, "rows", .list([.int(1), .int(2)]))
        let row = try XCTUnwrap(list.element(id: "row2"))
        let layer = try XCTUnwrap(list.attachmentLayers(id: "row2").first)
        for key in [LoomRowMotion.fadeKey, LoomRowMotion.enterKey, LoomRowMotion.positionKey, LoomRowMotion.boundsKey] {
            let animation = CABasicAnimation(keyPath: "opacity")
            animation.duration = 10
            layer.add(animation, forKey: key)
        }
        XCTAssertTrue(try launch(input))
        set(list, "canLand", .bool(true))
        let landing = try XCTUnwrap(self.landing(row, in: list))
        XCTAssertEqual(layer.animationKeys() ?? [], [], "the flight replaces the row's own entrance")
        XCTAssertEqual(landing.host.layer?.masksToBounds, false, "the row shows whole while it is away from its place")
    }

    func testARowScrolledIntoViewCatchesTheFlightWithItsWholeSnapshot() throws {
        let source = FakeImageSource()
        let list = try view("""
        state rows = [1]
        ScrollView {
            List(spacing: 0) {
                for k in rows key k {
                    ZStack(alignment: .topLeading) {
                        Image("peer:\\(k)").frame(width: 120, height: 80).offset(x: 200, y: 10).id("photo\\(k)")
                    }.frame(height: k == 5 ? 200 : 72).fillWidth()
                        .flightTarget(k == 5 ? "send" : "", hold: 0.2, content: [200, 10, 120, 80], standIn: true)
                }
            }
        }.fillWidth().fillHeight().id("rows")
        """)
        list.images = source
        let input = try view(composer, frame: NSRect(x: 0, y: 0, width: 400, height: 60))
        XCTAssertTrue(try launch(input))
        set(list, "rows", .list((1 ... 5).map { .int($0) }))
        XCTAssertTrue(LoomFlights.isPending("send", in: window), "a row that is not whole in the viewport waits")
        let scrolled = try XCTUnwrap(list.scrollView("rows"))
        XCTAssertGreaterThan(scrolled.maxScrollOffset, 0)
        list.scrollRows(in: "rows", to: scrolled.maxScrollOffset, animated: false)
        list.updateNow()
        XCTAssertTrue(LoomFlights.isLanding("send", in: window))
        let image = try XCTUnwrap(list.attachmentLayers(id: "photo5").first)
        let poster = try XCTUnwrap(image.sublayers?.first { $0.name == ImageLayer.placeholderName })
        XCTAssertEqual(poster.contentsRect, CGRect(x: 0, y: 0, width: 1, height: 1))
    }

    func testOnlyANamedTargetAsksForALayer() {
        var style = Style()
        style.apply(.flightTarget, .record(LoomRecord(["id": .string(""), "hold": .double(0.5)])))
        XCTAssertNil(style.flightTargetId)
        XCTAssertFalse(style.needsLayer, "rows outside a flight stay without a layer of their own")
        style.apply(.flightTarget, .record(LoomRecord(["id": .string("send")])))
        XCTAssertEqual(style.flightTargetId, "send")
        XCTAssertTrue(style.needsLayer)
    }

    func testShrinkDropMatchesTheOldSpring() throws {
        let drop = LoomFlightDrop.shrink(to: 0.1, duration: 0.3, fadeDuration: 0.18)
        let animations = LoomFlights.dropAnimations(drop)
        XCTAssertEqual(animations.count, 2)
        let fade = try XCTUnwrap(animations.first as? CASpringAnimation)
        XCTAssertEqual(fade.keyPath, "opacity")
        XCTAssertEqual(fade.stiffness, 1000)
        XCTAssertEqual(Double(fade.speed), 0.5 / 0.18, accuracy: 1e-4)
        let scale = try XCTUnwrap(animations.last as? CASpringAnimation)
        XCTAssertEqual(scale.toValue as? CGFloat, 0.1)
        XCTAssertEqual(Double(scale.speed), 0.5 / 0.3, accuracy: 1e-4)
        XCTAssertEqual(LoomFlights.dropAnimations(.fade).count, 1)
    }

    func testEaseSamplesCoreAnimationCurves() {
        XCTAssertEqual(LoomTimingCurve(.named("linear")).value(at: 0.3), 0.3, accuracy: 1e-6)
        XCTAssertEqual(LoomTimingCurve(.named("easeInOut")).value(at: 0.5), 0.5, accuracy: 1e-6)
        XCTAssertEqual(LoomTimingCurve(.named("easeInOut")).value(at: 0.25), 0.129, accuracy: 0.002)
        XCTAssertEqual(LoomTimingCurve(.bezier(0.23, 1, 0.32, 1)).value(at: 1), 1)
    }

}
