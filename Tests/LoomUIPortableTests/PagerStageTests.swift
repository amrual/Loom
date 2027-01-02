import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest
#if LOOM_PORTABLE
import LoomNavigation
#endif

final class PagerStageTests: XCTestCase {
    private final class Stage: PagerStage, LoomRuntimeDelegate {
        let runtime: LoomRustSession
        let engine = LoomHostLayout(measurer: ZeroTextMeasurer())
        var size = CGSize(width: 200, height: 100)
        var held: [Element] = []
        var log: [String] = []
        var whileLayingOut: () -> Void = {}
        var whileScrolling: () -> Void = {}
        let paging = LoomViewPaging()
        var openRowHasEdge = false
        var glide: CGFloat?

        init(_ source: String, rightToLeft: Bool = false) throws {
            runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(source), trust: .untrusted))
            engine.rightToLeft = rightToLeft
            runtime.delegate = self
            layOut()
            pager.rendered = true
            for page in pager.layoutChildren { page.rendered = pager.pageAttached(page) }
        }

        var pager: Element { runtime.root }
        var pages: [Element] { pager.layoutChildren }

        func layOut() {
            _ = runtime.flush()
            engine.placePage(runtime, in: size)
        }

        func isRendered(_ element: Element) -> Bool { element.rendered }

        func holdsLayout(in page: Element) -> Bool { held.contains { $0 === page } }

        func layOutHeldChanges() {
            log.append("layout")
            held = []
            whileLayingOut()
            layOut()
        }

        func applyScroll(_ pager: Element) {
            log.append("scroll \(Int(pager.scrollOffset.x))")
            for page in pages { page.rendered = pager.pageAttached(page) }
            whileScrolling()
        }

        func hit(_ e: Element, _ p: CGPoint, _ match: (Element) -> Bool) -> (Element, CGPoint)? {
            func found(_ e: Element, _ p: CGPoint) -> (Element, CGPoint)? {
                let own = CGPoint(x: p.x - e.frame.minX, y: p.y - e.frame.minY)
                guard e.kind.isTransparent || e.frame.contains(p) else { return nil }
                let inner = e.kind.isTransparent ? p : CGPoint(x: own.x + (e.kind.isScroll ? e.scrollOffset.x : 0), y: own.y)
                for child in e.children.reversed() { if let hit = found(child, inner) { return hit } }
                return !e.kind.isTransparent && match(e) ? (e, own) : nil
            }
            return found(e, p)
        }

        func drawnContains(_ e: Element, _ p: CGPoint) -> Bool { rect(of: e).contains(p) }

        func rect(of e: Element) -> CGRect {
            sequence(first: e, next: \.layoutParent).dropFirst().reduce(e.frame) { $0.offsetBy(dx: $1.frame.minX - $1.scrollOffset.x, dy: $1.frame.minY) }
        }

        func updateNow() {
            log.append("update")
            layOut()
        }

        func endGlide(of pager: Element) -> CGFloat? {
            defer { glide = nil }
            return glide
        }

        var loomCallOrigin: AnyObject { self }
        func loomRuntime(_ runtime: LoomRustSession, emitted name: String, args: [Value]) {
            log.append("\(name) \(args[0].asDouble ?? .nan)\(args.contains(.bool(true)) ? " animated" : "")")
        }

        func loomRuntimeNeedsFlush(_ runtime: LoomRustSession) {}

        func takeLog() -> [String] {
            defer { log = [] }
            return log
        }
    }

    private func stage(page: Int = 0, pages: Int = 3, rightToLeft: Bool = false) throws -> Stage {
        try Stage("""
        state page = \(page)
        state count = \(pages)
        Pager(selection: $page) { for i in range(count) key i { Rect() } }.onPage { emit("page", position, animated) }
        """, rightToLeft: rightToLeft)
    }

    func testAnEdgeZoneClaimsBothEndsOfTheRow() throws {
        let stage = try stage(), row = Element(node: 0, kind: .rect)
        row.frame = CGRect(x: 0, y: 0, width: 100, height: 50)
        func claims(_ options: LoomRecord, _ x: CGFloat) -> Bool { stage.revealEdgeClaims(row, options, at: CGPoint(x: x, y: 25)) }
        XCTAssertEqual([0, 20, 20.5, 79.5, 80, 100].map { claims(LoomRecord(["edge": 20]), $0) }, [true, true, false, false, true, true])
        for open in [LoomRecord(), LoomRecord(["edge": 0]), LoomRecord(["edge": -5])] { XCTAssertTrue(claims(open, 50)) }
    }

    private func swipe(_ stage: Stage, _ fingers: [CGFloat], at p: CGPoint = CGPoint(x: 100, y: 50), from time: Double = 0, ends: LoomEventPhase? = .ended) {
        func send(_ finger: CGFloat, _ phase: LoomEventPhase, _ time: Double) {
            _ = stage.pagerScrollWheel(InputEventStub(dx: LoomPlatformView.isScrollInverted ? finger : -finger, phase: phase, at: time), at: p)
        }
        send(0, .began, time)
        for (index, finger) in fingers.enumerated() { send(finger, .changed, time + 0.01 * Double(index + 1)) }
        if let ends { send(0, ends, time + 1) }
    }

    func testASwipePastAThirdTurnsThePageAndTellsItBeforeTheUpdate() throws {
        for (rightToLeft, first, last, next) in [(false, -30, CGFloat(-50), CGFloat(200)), (true, 30, 50, 200)] as [(Bool, CGFloat, CGFloat, CGFloat)] {
            let stage = try stage(rightToLeft: rightToLeft)
            let from: CGFloat = rightToLeft ? 320 : 80
            swipe(stage, [first, last])
            XCTAssertEqual(stage.takeLog(), ["scroll \(rightToLeft ? 400 : 0)", "scroll \(Int(from))", "page 0.4", "page 1.0 animated", "update"])
            XCTAssertEqual(stage.runtime.value(of: "page"), .int(1))
            XCTAssertEqual([stage.pager.scrollOffset.x, stage.pager.revealAnimationFrom, stage.pager.pagerOffset], [next, from, 0])
            XCTAssertEqual(stage.pager.pagerKeep, 0, "the page that leaves is drawn until the glide ends")
        }
    }

    func testAFastShortSwipeUsesThePageDirectionAndReleasesOnce() throws {
        for rtl in [false, true] {
            let stage = try stage(page: 1, rightToLeft: rtl)
            let point = CGPoint(x: 100, y: 50)
            swipe(stage, [rtl ? 12 : -12], ends: nil)
            XCTAssertTrue(stage.paging.gesture.isPaging)
            XCTAssertEqual(stage.pager.pagerKeep, 2)
            XCTAssertEqual(stage.runtime.value(of: "page"), .int(1))
            _ = stage.pagerScrollWheel(InputEventStub(phase: .ended, at: 0.03), at: point)
            XCTAssertFalse(stage.paging.gesture.isPaging)
            XCTAssertEqual(stage.runtime.value(of: "page"), .int(2))
            XCTAssertEqual(stage.takeLog().suffix(2), ["page 2.0 animated", "update"])
            XCTAssertTrue(stage.pagerScrollWheel(InputEventStub(dx: 20, momentum: .ended, at: 0.04), at: point))
            XCTAssertEqual(stage.takeLog(), [])
        }
    }

    func testAShortOrACancelledSwipeGoesBackToItsPage() throws {
        for (fingers, end, left) in [([-30, -10], LoomEventPhase.ended, 40), ([-30, -90], .cancelled, 120)] as [([CGFloat], LoomEventPhase, Int)] {
            let stage = try stage()
            swipe(stage, fingers, ends: end)
            XCTAssertEqual(stage.takeLog().suffix(3), ["page \(Double(left) / 200)", "page 0.0 animated", "scroll 0"])
            XCTAssertEqual(stage.runtime.value(of: "page"), .int(0))
            XCTAssertEqual(stage.pager.revealAnimationFrom, CGFloat(left))
            XCTAssertEqual(stage.pager.pagerKeep, 1)
        }
    }

    func testASwipeThatEndsWhereItBeganLeavesNothingBehind() throws {
        let stage = try stage()
        swipe(stage, [-30, 30])
        XCTAssertEqual(stage.takeLog().suffix(2), ["page 0.0 animated", "scroll 0"])
        XCTAssertTrue(stage.pager.revealAnimationFrom.isNaN)
        XCTAssertEqual(stage.pager.pagerKeep, -1)
        XCTAssertEqual(stage.pages.map(\.rendered), [true, false, false])
    }

    func testADocumentThatRefusesThePageHearsTheOldOneAgain() throws {
        let stage = try Stage("""
        state page = 0
        Pager(selection: page) { Rect(); Rect() }.onChange { emit("asked", newValue) }.onPage { emit("page", position, animated) }
        """)
        swipe(stage, [-30, -50])
        XCTAssertEqual(stage.takeLog().suffix(5), ["asked 1.0", "page 1.0 animated", "update", "page 0.0 animated", "scroll 0"])
        XCTAssertEqual(stage.pager.revealAnimationFrom, 80)
    }

    func testAPositionThatTheDocumentKeepsUpdatesItOnceInEachStep() throws {
        let stage = try Stage("""
        state page = 0
        state place = 0.0
        Pager(selection: $page) { Rect(); Rect() }.onPage { place = position; emit("page", position, animated) }
        """)
        swipe(stage, [-30, -50])
        XCTAssertEqual(stage.takeLog(), ["scroll 0", "scroll 80", "page 0.4", "update", "page 1.0 animated", "update"])
        XCTAssertEqual(stage.runtime.value(of: "place"), .double(1))
    }

    func testASecondSwipeGoesOnFromWhereTheGlideIs() throws {
        for (rightToLeft, shown, finger, place) in [(false, 150, 20, 130), (true, 250, -20, 270)] as [(Bool, CGFloat, CGFloat, Int)] {
            let stage = try stage(page: 1, rightToLeft: rightToLeft)
            stage.pager.pagerKeep = 0
            stage.pages[0].rendered = true
            stage.glide = shown
            swipe(stage, [finger], ends: nil)
            XCTAssertEqual(stage.takeLog(), ["scroll \(Int(shown))", "scroll \(place)", "page 0.65"])
            XCTAssertNil(stage.glide)
        }
    }

    func testAPageChosenDuringTheSwipeIsNotTurnedAgain() throws {
        let stage = try stage(), p = CGPoint(x: 100, y: 50)
        swipe(stage, [-30], ends: nil)
        stage.runtime.set("page", 1)
        stage.layOut()
        _ = stage.pagerScrollWheel(InputEventStub(dx: LoomPlatformView.isScrollInverted ? -90 : 90, phase: .changed, at: 0.5), at: p)
        XCTAssertEqual(stage.pager.pagerOffset, -90)
        _ = stage.pagerScrollWheel(InputEventStub(phase: .ended, at: 2), at: p)
        XCTAssertEqual(stage.runtime.value(of: "page"), .int(1), "the swipe began on another page")
    }

    func testAllPagesCanLeaveDuringASwipe() throws {
        let stage = try stage()
        swipe(stage, [-30], ends: nil)
        stage.runtime.set("count", .int(0))
        stage.layOut()
        XCTAssertEqual(stage.pager.pageCount, 0)
        stage.trackPager(stage.pager, -30)
        XCTAssertEqual(stage.pager.pagerOffset, 0)
    }

    func testWhatIsUnderThePointerKeepsTheSwipeFromThePager() throws {
        let row = "Rect().fillWidth().fillHeight().reveal(trailing: [[\"id\": \"pin\", \"title\": \"Pin\"]]"
        for (page, modifiers, x, turns) in [
            ("Rect()", "", 100, 1), ("Rect()", ".disabled(true)", 100, 0), ("Rect()", ".blocksPaging()", 100, 0), ("Rect().blocksPaging()", "", 100, 0),
            ("ScrollView(.horizontal) { Rect().frame(width: 400, height: 100) }.fillWidth().fillHeight()", "", 100, 0),
            ("ScrollView(.horizontal) { Rect().frame(width: 100, height: 100) }.fillWidth().fillHeight()", "", 100, 1),
            ("Rect().fillWidth().fillHeight().onSwipe { emit(\"swiped\", 0) }", "", 100, 0),
            ("\(row)) {}", "", 100, 0), ("\(row), edge: 40) {}", "", 100, 1), ("\(row), edge: 40) {}", "", 190, 0), ("\(row)) {}.disabled(true)", "", 100, 1),
        ] as [(String, String, CGFloat, Int)] {
            let stage = try Stage("state page = 0\nPager(selection: $page) { \(page); Rect() }\(modifiers)")
            swipe(stage, [-30, -50], at: CGPoint(x: x, y: 50))
            XCTAssertEqual(stage.runtime.value(of: "page"), .int(turns), "\(page)\(modifiers) at \(x)")
        }
    }

    func testOnlyAnOpenRowWithAnEdgeKeepsThePager() throws {
        for (edge, turns) in [("", 1), (", edge: 40", 0)] {
            let stage = try stage()
            stage.openRowHasEdge = !edge.isEmpty
            swipe(stage, [-30, -50])
            XCTAssertEqual(stage.runtime.value(of: "page"), .int(turns), edge)
        }
    }

    func testAPagerThatIsNotShownOrNotUnderThePointerStays() throws {
        let hidden = try stage()
        hidden.pager.rendered = false
        swipe(hidden, [-30, -50])
        let beside = try stage()
        swipe(beside, [-30, -50], at: CGPoint(x: 100, y: 150))
        let single = try stage(pages: 1)
        swipe(single, [-30, -50])
        let first = try stage()
        swipe(first, [30, 50])
        let last = try stage(page: 2)
        swipe(last, [-30, -50])
        for stage in [hidden, beside, single, first, last] { XCTAssertEqual(stage.takeLog(), []) }
        XCTAssertNil(beside.paging.pager)
    }

    func testTheNeighbourStaysWhileTheFingerHoldsThePage() throws {
        let stage = try stage()
        swipe(stage, [-30, -50], ends: nil)
        stage.pagerSettled(stage.pager)
        XCTAssertEqual(stage.pager.pagerKeep, 1)
        stage.paging.gesture.reset()
        stage.pagerSettled(stage.pager)
        XCTAssertEqual(stage.pager.pagerKeep, -1)
    }

    func testASwipeThatIsBrokenOffRestsAtOnce() throws {
        let stage = try stage()
        swipe(stage, [-30, -50], ends: nil)
        stage.log = []
        stage.glide = 20
        stage.endPaging()
        XCTAssertEqual(stage.takeLog(), ["scroll 0", "page 0.0"])
        XCTAssertNil(stage.glide)
        XCTAssertNil(stage.paging.pager)
        XCTAssertFalse(stage.paging.gesture.isPaging)
        stage.endPaging()
        XCTAssertEqual(stage.takeLog(), [])
    }

    func testTheFirstStepOnlyAttachesTheNeighbourAndTheNextOnesFollowTheFinger() throws {
        let stage = try stage()
        stage.trackPager(stage.pager, -30)
        XCTAssertEqual(stage.takeLog(), ["scroll 0"], "the page appears before anything moves")
        XCTAssertEqual(stage.pager.pagerKeep, 1)
        XCTAssertEqual(stage.pager.pagerOffset, -30)
        XCTAssertEqual(stage.pages.map(\.rendered), [true, true, false])
        stage.trackPager(stage.pager, -20)
        XCTAssertEqual(stage.takeLog(), ["scroll 50", "page 0.25"])
        stage.trackPager(stage.pager, 10)
        XCTAssertEqual(stage.takeLog(), ["scroll 40", "page 0.2"])
    }

    func testRightToLeftPagesScrollTheOtherWayToTheSamePosition() throws {
        let stage = try stage(rightToLeft: true)
        XCTAssertEqual(stage.pager.scrollOffset.x, 400)
        stage.trackPager(stage.pager, -30)
        stage.trackPager(stage.pager, -20)
        XCTAssertEqual(stage.takeLog(), ["scroll 400", "scroll 350", "page 0.25"])
    }

    func testAChangedNeighbourIsLaidOutBeforeItMoves() throws {
        let stage = try stage()
        stage.held = [stage.pages[1]]
        stage.trackPager(stage.pager, -30)
        XCTAssertEqual(stage.takeLog(), ["layout", "scroll 0"])
        XCTAssertEqual(stage.pager.pagerOffset, -30)
        stage.trackPager(stage.pager, -20)
        XCTAssertEqual(stage.takeLog(), ["scroll 50", "page 0.25"], "it is laid out once")
    }

    func testANeighbourThatIsAlreadyShownWaitsForItsLayoutWithoutScrolling() throws {
        let stage = try stage()
        stage.pages[1].rendered = true
        stage.held = [stage.pages[1]]
        stage.trackPager(stage.pager, -30)
        XCTAssertEqual(stage.takeLog(), ["layout"])
        XCTAssertEqual(stage.pager.pagerOffset, -30)
    }

    func testANeighbourLeftAtAnOldWidthIsMeasuredAgain() throws {
        let stage = try stage()
        stage.engine.visibleResizeOnly = true
        stage.size.width = 160
        stage.layOut()
        XCTAssertTrue(stage.engine.hasDeferredResize)
        XCTAssertEqual(stage.pages[1].frame.width, 200)
        XCTAssertTrue(stage.pages[1].awaitsMeasure)
        stage.trackPager(stage.pager, -30)
        XCTAssertEqual(stage.takeLog(), ["layout", "scroll 0"])
        XCTAssertFalse(stage.pages[1].awaitsMeasure)
        XCTAssertEqual(stage.pages[1].frame.width, 160)
    }

    func testASelectionThatChangesDuringTheLayoutDropsTheStep() throws {
        let stage = try stage()
        stage.held = [stage.pages[1]]
        stage.whileLayingOut = { stage.runtime.set("page", .int(1)) }
        stage.trackPager(stage.pager, -30)
        XCTAssertEqual(stage.pager.selectedPage, 1)
        XCTAssertEqual(stage.pager.pagerOffset, 0)
    }

    func testPagesThatChangeDuringTheLayoutDropTheStep() throws {
        let stage = try stage()
        stage.held = [stage.pages[1]]
        stage.whileLayingOut = { stage.runtime.set("count", .int(4)) }
        stage.trackPager(stage.pager, -30)
        XCTAssertEqual(stage.pager.pageCount, 4)
        XCTAssertEqual(stage.pager.pagerOffset, 0)
    }

    func testThePositionIsTheOneThatIsLeftAfterScrolling() throws {
        let stage = try stage()
        stage.trackPager(stage.pager, -30)
        stage.whileScrolling = { stage.pager.pagerOffset = 0 }
        stage.log = []
        stage.trackPager(stage.pager, -20)
        XCTAssertEqual(stage.takeLog(), ["scroll 50", "page 0.0"])
    }

    func testThereIsNoTravelPastTheFirstAndTheLastPage() throws {
        for (page, delta) in [(0, CGFloat(500)), (2, -500)] {
            let stage = try stage(page: page)
            stage.trackPager(stage.pager, delta)
            XCTAssertEqual(stage.pager.pagerOffset, 0)
            XCTAssertEqual(stage.pager.pagerKeep, -1)
            XCTAssertEqual(stage.takeLog(), ["scroll \(page * 200)", "page \(CGFloat(page))"])
        }
    }

    func testTurningBackAcrossTheSelectedPageAttachesTheOtherNeighbour() throws {
        let stage = try stage(page: 1)
        stage.trackPager(stage.pager, -30)
        XCTAssertEqual(stage.pager.pagerKeep, 2)
        stage.trackPager(stage.pager, 50)
        XCTAssertEqual(stage.pager.pagerKeep, 0)
        XCTAssertEqual(stage.pages.map(\.rendered), [true, true, false])
        XCTAssertEqual(stage.takeLog(), ["scroll 200", "scroll 200"])
        stage.trackPager(stage.pager, 0)
        XCTAssertEqual(stage.takeLog(), ["scroll 180", "page 0.9"])
    }

    func testAPagerWithoutWidthDoesNotMove() throws {
        let stage = try stage()
        stage.size = .zero
        stage.layOut()
        stage.trackPager(stage.pager, -30)
        XCTAssertEqual(stage.takeLog(), [])
        XCTAssertEqual(stage.pager.pagerKeep, -1)
    }

    func testACaughtPageGoesOnFromWhereItIsShown() throws {
        for (rightToLeft, x, next) in [(false, CGFloat(260), 270), (true, 140, 130)] {
            let stage = try stage(page: 1, rightToLeft: rightToLeft)
            stage.pager.pagerKeep = 2
            stage.catchPager(stage.pager, at: x)
            XCTAssertEqual(stage.pager.pagerOffset, -60)
            stage.trackPager(stage.pager, -10)
            XCTAssertEqual(stage.takeLog(), ["scroll \(Int(x))", "scroll \(next)", "page 1.35"])
        }
    }

    func testTheNeighbourLeavesOnceWhenThePageSettles() throws {
        let stage = try stage()
        stage.trackPager(stage.pager, -30)
        stage.log = []
        stage.releasePages(of: stage.pager)
        XCTAssertEqual(stage.pages.map(\.rendered), [true, false, false])
        stage.releasePages(of: stage.pager)
        XCTAssertEqual(stage.takeLog().count, 1)
    }

    func testAnEndedSwipeRestsOnTheSelectedPage() throws {
        for (rightToLeft, rest) in [(false, 200), (true, 200)] {
            let stage = try stage(page: 1, rightToLeft: rightToLeft)
            XCTAssertFalse(stage.pager.isTurningPages)
            stage.trackPager(stage.pager, -30)
            stage.trackPager(stage.pager, -30)
            stage.pager.revealAnimationFrom = 10
            XCTAssertTrue(stage.pager.isTurningPages)
            stage.log = []
            stage.restPager(stage.pager)
            XCTAssertFalse(stage.pager.isTurningPages)
            XCTAssertTrue(stage.pager.revealAnimationFrom.isNaN)
            XCTAssertEqual(stage.takeLog(), ["scroll \(rest)", "page 1.0"])
        }
    }

    func testAKeptPageAloneStillCountsAsTurning() throws {
        let stage = try stage()
        stage.trackPager(stage.pager, -30)
        stage.trackPager(stage.pager, 30)
        XCTAssertEqual(stage.pager.pagerOffset, 0)
        XCTAssertTrue(stage.pager.isTurningPages)
    }

    func testAPagerHoldsTheSwipeBackOnlyWhenItIsShownAndPastItsFirstPage() throws {
        func holds(page: Int, _ modifiers: String = "", outer: String = "", rendered: Bool = true) throws -> Bool {
            let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
            state page = \(page)
            VStack { VStack { Pager(selection: $page) { Rect(); Rect() }\(modifiers) }\(outer) }
            """), trust: .untrusted))
            func pager(in e: Element) -> Element? { e.isPager ? e : e.children.lazy.compactMap(pager).first }
            try XCTUnwrap(pager(in: runtime.root)).rendered = rendered
            return runtime.root.holdsTurnedPager(isRendered: \.rendered)
        }
        XCTAssertTrue(try holds(page: 1))
        XCTAssertFalse(try holds(page: 0))
        XCTAssertFalse(try holds(page: 1, rendered: false))
        XCTAssertFalse(try holds(page: 1, ".disabled(true)"))
        XCTAssertFalse(try holds(page: 1, ".hidden(true)"))
        XCTAssertFalse(try holds(page: 1, outer: ".hidden(true)"))
    }

    func testAPagerInsideOneThatIsNotShownStillHoldsTheSwipeBack() throws {
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile("""
        Pager(selection: 1) { Rect(); Pager(selection: 1) { Rect(); Rect() } }
        """), trust: .untrusted))
        let inner = try XCTUnwrap(runtime.root.children.first { $0.isPager })
        inner.rendered = true
        XCTAssertFalse(runtime.root.rendered)
        XCTAssertTrue(runtime.root.holdsTurnedPager(isRendered: \.rendered))
    }
}

#if LOOM_PORTABLE
final class HorizontalSwipeOwnerTests: XCTestCase {
    func testARowKeepsTheSwipeNearEitherEdge() throws {
        let window = LoomViewWindow(size: CGSize(width: 200, height: 20))
        let document = try LoomCompiler.compile(#"Rect().frame(width: 200, height: 20).reveal(trailing: [["id": "pin", "title": "Pin"]]) { }"#)
        let view = LoomView(document: document, context: LoomUIContext(theme: .light, localize: { $0 }),
                            frame: CGRect(x: 0, y: 0, width: 200, height: 20), trust: .app)
        window.root.addSubview(view)
        func owns(_ x: CGFloat, zone: CGFloat = 20) -> Bool {
            view.ownsHorizontalSwipe(atWindowPoint: view.convert(CGPoint(x: x, y: 5), to: nil)) { min(zone, $0 / 2) }
        }
        XCTAssertEqual([0, 20, 20.5, 100, 179.5, 180, 199.99].map { owns($0) }, [true, true, false, false, false, true, true])
        XCTAssertFalse(owns(5, zone: 0))
        XCTAssertTrue(owns(100, zone: 500))
    }
}
#endif
