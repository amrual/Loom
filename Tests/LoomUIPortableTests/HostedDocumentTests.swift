import CLoomBridge
import LoomCompiler
import LoomCore
import LoomGeometry
@testable import LoomUI
import XCTest

final class HostedDocumentTests: XCTestCase {
    private struct Poses: LoomHitWalkHost {
        static var poses: [String: LoomTransform3D] = [:]
        static func localPose(_ e: Element) -> LoomTransform3D? { poses[e.style.id] }
        static func inHitShape(_ e: Element, _ p: CGPoint) -> Bool { !e.style.roundHit || Element.inHitCircle(e.frame.size, p) }
        let runtime: LoomRustSession
        func hit(_ e: Element, _ p: CGPoint, _ match: (Element) -> Bool) -> (Element, CGPoint)? { runtime.pageHit(p, match).map { ($0.element, $0.local) } }
    }

    private final class Page {
        let session: LoomLayoutSession
        var document: LoomHostedDocument<Poses> { LoomHostedDocument(runtime: session.runtime, host: Poses(runtime: session.runtime)) }

        init(_ source: String, visibleRowsOnly: Bool = false) throws {
            session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroTextMeasurer(), visibleRowsOnly: visibleRowsOnly)
            layout()
        }

        func layout() { _ = session.layout(in: CGSize(width: 200, height: 200)) }

        func value(_ name: String) -> Value? { session.runtime.value(of: name) }
    }

    override func tearDown() {
        Poses.poses = [:]
        super.tearDown()
    }

    func testTheTopmostClickableElementTakesTheClick() throws {
        let page = try Page("""
        state hit = "none"
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 80, height: 80).onTap { hit = "back" }
            Rect().frame(width: 40, height: 40).onTap { hit = "front" }
            Rect().frame(width: 40, height: 40).margin(top: 40).onTap { hit = "disabled" }.disabled(true)
            Rect().frame(width: 40, height: 40).margin(leading: 40, top: 40).hidden(true).onTap { hit = "hidden" }
            Rect().frame(width: 20, height: 20)
        }.frame(width: 200, height: 200)
        """)
        for (x, y, expected) in [(10, 10, "front"), (30, 60, "back"), (60, 60, "back"), (60, 10, "back")] as [(CGFloat, CGFloat, String)] {
            page.session.runtime.set("hit", .string("none"))
            XCTAssertTrue(page.document.takesClick(at: CGPoint(x: x, y: y)))
            XCTAssertTrue(page.document.click(at: CGPoint(x: x, y: y)))
            XCTAssertEqual(page.value("hit"), .string(expected))
        }
        XCTAssertFalse(page.document.takesClick(at: CGPoint(x: 120, y: 120)))
        XCTAssertFalse(page.document.click(at: CGPoint(x: 120, y: 120)))
    }

    func testAToggleFlipsItsBindingOrReportsTheNewValue() throws {
        let page = try Page("""
        state on = false
        state wanted = false
        state taps = 0
        VStack(alignment: .leading, spacing: 0) {
            Toggle(isOn: $on).frame(width: 40, height: 40).onTap { taps += 1 }
            Toggle(value: wanted).frame(width: 40, height: 40).onChange { wanted = newValue }
        }.frame(width: 200, height: 200, alignment: .topLeading)
        """)
        let toggles = page.session.runtime.root.children
        for (index, state) in [(0, "on"), (1, "wanted")] {
            let frame = toggles[index].layoutFrameInRoot
            for expected in [true, false] {
                XCTAssertTrue(page.document.click(at: CGPoint(x: frame.midX, y: frame.midY)))
                XCTAssertEqual(page.value(state), .bool(expected), state)
                page.layout()
            }
        }
        XCTAssertEqual(page.value("taps"), .int(2))
    }

    func testABusyElementTakesTheClickWithoutActing() throws {
        let page = try Page("""
        state loading = true
        state taps = 0
        state behind = 0
        state on = false
        ZStack(alignment: .topLeading) {
            Rect().frame(width: 200, height: 200).onTap { behind += 1 }
            VStack(spacing: 0) {
                Rect().frame(width: 40, height: 40).onTap { taps += 1 }
                Toggle(isOn: $on).id("toggle")
            }.busy(loading)
            Rect().frame(width: 40, height: 40).margin(leading: 160).onTap { loading = false }
        }.frame(width: 200, height: 200)
        """)
        let toggle = try XCTUnwrap(page.document.element(id: "toggle")).layoutFrameInRoot
        let points = [CGPoint(x: 20, y: 20), CGPoint(x: toggle.midX, y: toggle.midY)]
        for point in points { XCTAssertFalse(page.document.click(at: point)) }
        XCTAssertEqual(page.value("taps"), .int(0))
        XCTAssertEqual(page.value("behind"), .int(0))
        XCTAssertEqual(page.value("on"), .bool(false))

        XCTAssertTrue(page.document.click(at: CGPoint(x: 180, y: 20)))
        page.layout()
        for point in points { XCTAssertTrue(page.document.click(at: point)) }
        XCTAssertEqual(page.value("taps"), .int(1))
        XCTAssertEqual(page.value("on"), .bool(true))
    }

    func testAnElementHiddenSinceTheLastLayoutTakesNoClick() throws {
        let page = try Page("""
        state gone = false
        ZStack { Rect().fillWidth().fillHeight().onTap { gone = true } }.hidden(gone).frame(width: 200, height: 200)
        """)
        XCTAssertTrue(page.document.click(at: CGPoint(x: 20, y: 20)))
        _ = page.session.runtime.flush()
        XCTAssertFalse(page.document.click(at: CGPoint(x: 20, y: 20)))
    }

    func testATrackKeepsNoTimesOfAViewAtRest() {
        let stops: [Double] = [0, 0, 0, 1, 1, 2, 0, 2, 1, 1]
        let times: [Double] = [0, 1, 2, 3, 4, 5]
        var frames = [LoomPathFrame](repeating: .init(), count: 6)
        let run = loom_path_run(stops, stops.count, 0, times, times, times.count, 0, &frames, frames.count)
        XCTAssertEqual(frames.prefix(run.count).map(\.time), [0, 1, 2, 5])
        XCTAssertEqual(frames.prefix(run.count).map(\.y), [0, 1, 2, 2])
        let still: [Double] = [0, 0, 20, 1, 1, 10, 0, 10, 1, 1]
        XCTAssertEqual(loom_path_run(still, still.count, 5, [0, 1], [0, 0], 2, 5, &frames, frames.count).count, 0)
    }

    func testMirroredScrollPathKeepsTheVerticalDefaultAndInterpolatesEveryChannel() throws {
        let path = try XCTUnwrap(LoomScrollPath(.record(["offset": 0, "at": [0, 20], "x": [3, 13], "scale": [2, 4], "opacity": [1, 0]]), mirrored: true))
        let change = try XCTUnwrap(path.change(at: 10))
        XCTAssertTrue(path.fades)
        XCTAssertEqual(change.move, CGPoint(x: -5, y: 0))
        XCTAssertEqual(change.scale, 1.5)
        XCTAssertEqual(change.opacity, 0.5)
    }

    func testAScrollPathCarriesTheViewAndEverythingInIt() throws {
        let page = try Page("""
        ZStack(alignment: .topLeading) {
            ZStack(alignment: .topLeading) { Rect().frame(width: 20, height: 10).margin(leading: 10, top: 10).id("child") }.frame(width: 40, height: 40)
                .offset(x: 10, y: 100).scrollPath(offset: 0, at: [0, 200], x: [10, 50], y: [100, 0], scale: [1, 0.5], opacity: [1, 0.2]).id("view")
        }.frame(width: 200, height: 200)
        """)
        let view = try XCTUnwrap(page.document.element(id: "view")), child = try XCTUnwrap(page.document.element(id: "child"))
        Poses.poses["view"] = LoomTransform3D.identity.translatedBy(x: 10, y: 100, z: 0)
        Poses.notePose(view, true)
        var document = page.document
        for (offset, place, opacity) in [(nil, CGRect(x: 20, y: 110, width: 20, height: 10), 1), (0, CGRect(x: 20, y: 110, width: 20, height: 10), 1),
                                         (200, CGRect(x: 55, y: 5, width: 10, height: 5), 0.2)] as [(CGFloat?, CGRect, CGFloat)] {
            document.pageOffset = offset
            XCTAssertEqual(document.posedFrame(of: child), place)
            XCTAssertEqual(document.posedLayer(of: child).frame, place)
            XCTAssertEqual(document.pageOffset.flatMap { LoomScrollPath(view)?.change(at: $0)?.opacity } ?? 1, opacity)
            XCTAssertEqual(document.pageOffset.flatMap { LoomScrollPath(child)?.change(at: $0)?.opacity } ?? 0.5, 0.5)
        }
    }
}
