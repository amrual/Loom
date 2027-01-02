#if DEBUG && os(macOS)
import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

/// What the Mac view does around a row the Rust page holds swiped open, on a page shown in a window.
final class SwipedRowPressTests: RustPageTestCase {
    private static let source = """
    state rows = [1, 2, 3]
    state text = ""
    state actions = [["id": "delete", "title": "Delete", "destructive": true]]
    VStack(spacing: 0) {
        TextField("Search", text: $text).frame(height: 30).fillWidth().id("search")
        ScrollView {
            List(spacing: 0) {
                for r in rows key r {
                    Rect().fill(.card).frame(height: 62).fillWidth()
                        .reveal(trailing: actions) { emit("reveal", action) }
                }
            }
        }.fillHeight()
    }.fillWidth().fillHeight()
    """
    private static var clock: UInt64 = 7_000_000_000_000

    private final class Emitted { var actions: [String] = [] }

    private func play(_ check: (RustPageTestCase.Hand, Emitted) throws -> Void) throws {
        _ = try playPage(Self.source, size: CGSize(width: 400, height: 330)) { hand in
            let emitted = Emitted()
            hand.view.onEmit = { [weak emitted] name, args in
                if name == "reveal" { emitted?.actions.append(args.first?.asString ?? "") }
            }
            try check(hand, emitted)
        }
    }

    /// Two fingers along the row at `point`, then off the trackpad. The speed is the events', however long the machine takes between them.
    private func swipe(_ view: LoomMacPageView, by step: CGFloat, steps: Int, at point: CGPoint) {
        func wheel(_ finger: CGFloat, _ phase: Int64) {
            Self.clock += 50_000_000
            view.scrollWheel(with: fingerWheel(finger, phase: phase, at: Self.clock), at: point)
            CATransaction.flush()
        }
        wheel(0, 1)
        for _ in 0..<steps { wheel(step, 2) }
        wheel(0, 4)
        Self.clock += 10_000_000_000
    }

    private func openFirstRow(_ view: LoomMacPageView) {
        swipe(view, by: -30, steps: 3, at: CGPoint(x: 200, y: 61))
        RunLoop.main.run(until: Date().addingTimeInterval(1))
        view.updateNow()
        XCTAssertTrue(view.isRevealOpen, "the swipe leaves the row open")
    }

    /// A click, and whether the page took its press.
    @discardableResult private func click(_ hand: RustPageTestCase.Hand, _ x: CGFloat, _ y: CGFloat) throws -> Bool {
        try hand.send(.leftMouseDown, x, y)
        let tookIt = hand.view.windowPress != nil
        try hand.send(.leftMouseUp, x, y)
        RunLoop.main.run(until: Date().addingTimeInterval(0.3))
        hand.view.updateNow()
        return tookIt
    }

    func testCompilesToRevealProps() throws {
        let doc = try Document(data: LoomCompiler.compile(Self.source).encoded())
        let props = doc.nodes.flatMap { $0.props.map(\.key) }
        XCTAssertTrue(props.contains(.reveal))
        XCTAssertTrue(props.contains(.onReveal))
        XCTAssertThrowsError(try LoomCompiler.compile("Rect().reveal(sideways: []) { }"))
    }

    func testTheAppsIconsStopWhenTheirButtonsAreReplacedOrGoAway() throws {
        final class Playback { var playing = false }
        try play { hand, _ in
            let view = hand.view
            var icons: [Playback] = []
            view.makeRevealIcon = { _, _, side, _ in
                let playback = Playback()
                icons.append(playback)
                return LoomRevealIcon(layer: CALayer(), size: CGSize(width: side, height: side), verticalOffset: 0) { playback.playing = $0 }
            }
            openFirstRow(view)
            let first = try XCTUnwrap(icons.first)
            XCTAssertTrue(first.playing)
            view.runtime.set("actions", .list([.record(["id": .string("delete"), "title": .string("Remove")])]))
            view.updateNow()
            XCTAssertFalse(first.playing)
            view.closeReveal(animated: false)
            view.updateNow()
            XCTAssertEqual(icons.filter(\.playing).count, 0)
        }
    }

    func testALiveViewInTheRowMovesWithItToRest() throws {
        let source = """
        ZStack(alignment: .topLeading) {
            ZStack { Media("sample").frame(width: 30, height: 30).id("clip") }.frame(height: 62).fillWidth()
                .reveal(trailing: [["id": "pin", "title": "Pin"]]) { }
        }.fillWidth().fillHeight()
        """
        // The row only has a way to rest to share while motion is on: a test machine may have it off.
        let reduceMotion = LoomAccessibilityDisplay.reduceMotion
        LoomAccessibilityDisplay.reduceMotion = { false }
        defer { LoomAccessibilityDisplay.reduceMotion = reduceMotion }
        _ = try playPage(source, size: CGSize(width: 400, height: 330)) { hand in
            let view = hand.view
            view.media = { _, _ in EmptyControl() }
            view.updateNow()
            try hand.look("mounted", after: 0.2)
            let clip = try XCTUnwrap(view.element(id: "clip"))
            XCTAssertNotNil(view.nativeView(for: clip)?.superview, "the live view is mounted")
            swipe(view, by: -20, steps: 2, at: CGPoint(x: 200, y: 31))
            // The page draws the row's way to rest at the end of this turn of the run loop, and the live view takes it there.
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
            XCTAssertTrue(view.isRevealActive, "the swipe shows the buttons")
            let native = try XCTUnwrap(view.nativeView(for: clip))
            var shown: NSView? = native, keys: [String] = []
            while let each = shown, each !== view {
                keys += each.layer?.animationKeys() ?? []
                shown = each.superview
            }
            XCTAssertTrue(keys.contains("loom.reveal.nativePosition"), "layer \(native.layer != nil), animations \(keys)")
        }
    }

    func testDeleteRunsOnTheFirstClickWhileAFieldHasTheFocus() throws {
        try play { hand, emitted in
            let view = hand.view
            let window = try XCTUnwrap(view.window)
            XCTAssertTrue(view.focusField(id: "search"))
            let typing = window.firstResponder
            openFirstRow(view)
            XCTAssertTrue(window.firstResponder === typing, "the swipe leaves the field its focus")
            XCTAssertEqual(view.session.handle?.observe([.string("onOpenRow"), .double(362), .double(61), .null, .null])?.firstFlag, true, "the button is on the open row")
            XCTAssertTrue(try click(hand, 362, 61), "the page takes the press")
            XCTAssertEqual(emitted.actions, ["delete"])
            XCTAssertTrue(window.firstResponder === typing, "the field keeps the focus")
        }
    }

    func testAClickElsewhereOnlyClosesTheOpenRow() throws {
        try play { hand, emitted in
            let view = hand.view
            XCTAssertTrue(view.focusField(id: "search"))
            openFirstRow(view)
            try click(hand, 100, 280)
            XCTAssertEqual(emitted.actions, [])
            XCTAssertFalse(view.isRevealOpen)
        }
    }

    func testSurfacePaintsBehindTheContentsOfAFlattenedRow() throws {
        let source = """
        ScrollView {
            List(spacing: 0) {
                for r in [1, 2] key r {
                    ZStack(alignment: .topLeading) {
                        Rect().fill("#009900").frame(width: 110, height: 36).margin(leading: 145, top: 10)
                    }.frame(height: 62).fillWidth().id("row-\\(r)")
                        .reveal(trailing: [["id": "pin", "title": "Pin", "color": "#0000ff"]], surface: "#ff0000") { }
                }
            }
        }.fillWidth().fillHeight()
        """
        let view = try openPage(source, width: 400, height: 330, trust: .app, encoded: true)
        let window = makeWindow(view)
        window.orderFrontRegardless()
        defer { window.close() }
        view.updateNow()
        let row = try XCTUnwrap(view.frame(ofElement: "row-2"))
        swipe(view, by: -30, steps: 3, at: CGPoint(x: row.midX, y: row.midY))
        view.updateNow()
        XCTAssertTrue(view.isRevealOpen)
        func paints(_ layer: CALayer) -> [(CALayer, NSColor)] {
            let fill = (layer as? CAShapeLayer)?.fillColor ?? layer.backgroundColor
            let own = fill.flatMap(NSColor.init(cgColor:)).flatMap { $0.usingColorSpace(.sRGB) }.map { [(layer, $0)] } ?? []
            return own + (layer.sublayers ?? []).sorted { $0.zPosition < $1.zPosition }.flatMap(paints)
        }
        let root = try XCTUnwrap(view.layer), layers = paints(root)
        let surface = try XCTUnwrap(layers.firstIndex { $0.1.redComponent > 0.9 && $0.1.greenComponent < 0.1 })
        let ink = try XCTUnwrap(layers.firstIndex { $0.1.greenComponent > 0.5 && $0.1.redComponent < 0.1 && $0.0.convert($0.0.bounds, to: root).midY > row.minY })
        XCTAssertLessThan(surface, ink)
    }

    func testDragHandsItsRemainingMotionToCoreAnimationWhenInputPauses() throws {
        let reduceMotion = LoomAccessibilityDisplay.reduceMotion
        LoomAccessibilityDisplay.reduceMotion = { false }
        defer { LoomAccessibilityDisplay.reduceMotion = reduceMotion }
        try play { hand, _ in
            let view = hand.view, root = try XCTUnwrap(view.layer)
            var now = Date().timeIntervalSince1970
            func tracks(_ layer: CALayer) -> [CAKeyframeAnimation] {
                let own = (layer.animationKeys() ?? []).compactMap { layer.animation(forKey: $0) as? CAKeyframeAnimation }
                return own + (layer.sublayers ?? []).flatMap(tracks) + (layer.mask.map(tracks) ?? [])
            }
            func wheel(_ dx: CGFloat, _ phase: Int64) {
                now += 0.01
                view.scrollWheel(with: fingerWheel(dx, phase: phase, at: Self.clock), at: CGPoint(x: 200, y: 61))
                _ = view.display.advance(to: now)
                view.updateNow()
            }
            wheel(0, 1)
            for _ in 0..<6 {
                wheel(-22, 2)
                XCTAssertTrue(tracks(root).isEmpty)
            }
            XCTAssertTrue(view.isTrackingReveal)
            let motion = try XCTUnwrap(view.runtime.handle?.motion)
            XCTAssertEqual(motion.flags & (128 | 1), 128)
            now += 0.04
            _ = view.display.advance(to: now)
            view.updateNow()
            let animation = try XCTUnwrap(tracks(root).first { $0.keyPath == "opacity" || $0.keyPath == "transform.scale" })
            XCTAssertGreaterThan(animation.duration, 0)
            XCTAssertEqual(animation.values?.count, animation.keyTimes?.count)
            XCTAssertTrue(view.isTrackingReveal)
            wheel(-6, 2)
            XCTAssertTrue(tracks(root).isEmpty)
            wheel(0, 4)
        }
    }

    func testFallbackRowsPassVerticalWheelInputToTheHost() throws {
        let source = """
        ScrollView {
            VStack(spacing: 0) {
                Rect().fill(.card).frame(height: 62).fillWidth().id("row")
                    .reveal(trailing: [["id": "pin", "title": "Pin"]]) { }
                Rect().frame(height: 600).fillWidth().particles(style: "spoiler", stationary: true, revealed: false)
            }
        }.fillWidth().fillHeight()
        """
        let view = openPage(document: try LoomCompiler.compile(source), frame: CGRect(x: 0, y: 0, width: 400, height: 330), trust: .app, rendersInitially: false)
        view.effectBudget = .plugin
        let window = makeWindow(view)
        defer { window.close() }
        view.updateNow()
        XCTAssertEqual(view.effectBudget, .plugin)
        let row = try XCTUnwrap(view.element(id: "row"))
        let frame = view.rect(of: row), point = CGPoint(x: frame.midX, y: frame.midY)
        swipe(view, by: -30, steps: 3, at: point)
        XCTAssertFalse(view.isRevealActive)
        XCTAssertEqual(view.rect(of: row), frame)
        var heard: [LoomInputEvent] = []
        view.onUnconsumedScrollWheel = { heard.append($0); return true }
        let gesture = try [continuousWheel(phase: 1), continuousWheel(phase: 2, y: -80), continuousWheel(phase: 4)]
        for event in gesture { view.scrollWheel(with: event, at: point) }
        XCTAssertEqual(heard.map(\.eventPhase.rawValue), gesture.map(\.phase.rawValue))
        XCTAssertEqual(heard.map(\.scrollingDeltaY), gesture.map(\.scrollingDeltaY))
    }
}
#endif
