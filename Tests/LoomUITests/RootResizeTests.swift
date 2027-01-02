import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class FramedMedia: LoomHostFramedControl {
    let view = NSView(frame: NSRect(x: 10, y: 20, width: 30, height: 40))
    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {}
}

final class RootResizeTests: XCTestCase {
    private func host(_ source: String, size: NSSize = NSSize(width: 300, height: 200)) throws -> (LoomMacPageView, NSWindow, FramedMedia) {
        let media = FramedMedia()
        let view = openPage(document: try LoomCompiler.compile(source), frame: NSRect(origin: .zero, size: size), trust: .app)
        view.media = { _, _ in media }
        let window = makeWindow(view, deferred: true)
        view.updateNow()
        return (view, window, media)
    }

    @MainActor func testAResizeThatMovesNoDrawnElementOnlyResizesTheHostLayers() throws {
        let (view, window, media) = try host("""
        ZStack(alignment: .topLeading) {
            Media("slot").frame(width: 0, height: 0)
            Rect().fill("#ff0000").frame(width: 40, height: 30).offset(x: 20, y: 10).aboveNatives().id("mark")
        }.fillWidth().fillHeight()
        """)
        defer { window.close() }
        let renders = view.renderPasses
        let mark = try XCTUnwrap(view.element(id: "mark"))
        let layer = try XCTUnwrap(view.attachmentLayer(id: "mark"))
        for width in [320, 360, 280] as [CGFloat] {
            view.setFrameSize(NSSize(width: width, height: 240))
            XCTAssertEqual(view.renderPasses, renders)
            XCTAssertEqual(view.display.upperRoot.frame, view.bounds)
            XCTAssertEqual(view.content.frame, view.bounds)
            XCTAssertEqual(view.rect(of: mark), CGRect(x: 20, y: 10, width: 40, height: 30))
            XCTAssertEqual(layer.bounds.size, CGSize(width: 40, height: 30))
            XCTAssertEqual(media.view.frame, NSRect(x: 10, y: 20, width: 30, height: 40), "a host-framed native keeps the frame its host gave it")
        }
    }

    @MainActor func testAResizeThatChangesADrawnElementStillRenders() throws {
        let (view, window, _) = try host("""
        ZStack(alignment: .topLeading) {
            Media("slot").frame(width: 0, height: 0)
            Rect().fill("#ff0000").fillWidth().frame(height: 30).id("bar")
        }.fillWidth().fillHeight()
        """)
        defer { window.close() }
        let renders = view.renderPasses
        view.setFrameSize(NSSize(width: 360, height: 200))
        XCTAssertGreaterThan(view.renderPasses, renders)
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "bar"))).width, 360)
    }

    @MainActor func testAResizeThatShiftsAContainerStillRenders() throws {
        let (view, window, _) = try host("""
        ZStack(alignment: .center) {
            ZStack { Rect().fill("#00ff00").frame(width: 20, height: 20).id("dot") }
        }.fillWidth().fillHeight()
        """)
        defer { window.close() }
        let renders = view.renderPasses
        view.setFrameSize(NSSize(width: 400, height: 200))
        XCTAssertGreaterThan(view.renderPasses, renders)
        XCTAssertEqual(view.rect(of: try XCTUnwrap(view.element(id: "dot"))).midX, 200)
    }

    @MainActor func testANativeThatAppKitAutoresizesIsStillPlacedByTheEngine() throws {
        let (view, window, media) = try host("""
        ZStack(alignment: .topLeading) {
            Media("slot").frame(width: 0, height: 0)
        }.fillWidth().fillHeight()
        """)
        defer { window.close() }
        media.view.autoresizingMask = [.width]
        let renders = view.renderPasses
        view.setFrameSize(NSSize(width: 360, height: 200))
        XCTAssertGreaterThan(view.renderPasses, renders, "AppKit moved a native, so the update takes the full path")
    }

    func testLayoutPlansReuseAResultOnlyForTheSameArguments() throws {
        let document = try LoomCompiler.compile("""
        state plan = nil
        state calls = 0
        on width(w, gap) {
            calls = calls + 1
            plan = ["width": w - gap, "calls": calls]
        }
        Rect()
        """)
        let plan = LoomLayoutPlan(document: document, reusesResults: true)
        XCTAssertEqual(plan.evaluate("width", [.double(100), .double(10)]).dimension("width"), 90)
        XCTAssertEqual(plan.evaluate("width", [.double(100), .double(10)]).dimension("calls"), 1)
        XCTAssertEqual(plan.evaluate("width", [.double(120), .double(10)]).dimension("width"), 110)
        XCTAssertEqual(plan.evaluate("width", [.double(120), .double(10)]).dimension("calls"), 2)
        let fresh = LoomLayoutPlan(document: document)
        XCTAssertEqual(fresh.evaluate("width", [.double(100), .double(10)]).dimension("calls"), 1)
        XCTAssertEqual(fresh.evaluate("width", [.double(100), .double(10)]).dimension("calls"), 2)
    }
}

final class ResizeHostTests: LoomUITestCase {
    private final class ResizingWindow: NSWindow {
        var dragging = true
        override var inLiveResize: Bool { dragging }
    }

    @MainActor func testLiveResizeKeepsCenteredHostedCardAndPlaceholderInStep() throws {
        let bounds = CGRect(x: 0, y: 0, width: 720, height: 600)
        let card = openPage(document: try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()"))
        let view = openPage(document: try LoomCompiler.compile("""
        ZStack {
            Rect().frame(width: 180, height: 40).fill(.accent).animation(duration: 0.2).id("placeholder")
            Media("card").frame(width: 320, height: 320).transition("slideRightFade@50/0.3/spring|fade/0.15/easeOut").id("card")
        }.fillWidth().fillHeight()
        """), frame: bounds, media: { _, _ in LoomHostedControl(card) }, rendersInitially: false)
        let window = ResizingWindow(view, frame: bounds, style: [.titled, .resizable])
        defer { window.close() }
        view.updateNow()
        view.viewWillStartLiveResize()
        defer { view.viewDidEndLiveResize() }
        for size in [CGSize(width: 840, height: 682), CGSize(width: 648, height: 510)] {
            view.setFrameSize(size)
            view.updateNow()
            XCTAssertEqual(card.frame.midX, size.width / 2)
            XCTAssertEqual(card.frame.midY, size.height / 2)
            let placeholder = try XCTUnwrap(view.attachmentLayer(id: "placeholder"))
            let frame = placeholder.convert(placeholder.bounds, to: view.layer)
            XCTAssertEqual(frame.midX, size.width / 2)
            XCTAssertEqual(frame.midY, size.height / 2)
            XCTAssertEqual(card.layer?.animationKeys() ?? [], [])
            XCTAssertNil(placeholder.animation(forKey: "position"))
        }
    }

    func testSplitViewCoalescesSlotRelayoutWhenFrameSizeChanges() {
        final class MockPane: LoomSplitPane {
            let view = layerBackedView()
            var relayoutFlags: [Bool] = []
            var slot: (CGFloat, CGFloat) = (0, 0)
            var splitPaneView: LoomPlatformView { view }
            func splitPaneSetSlot(leading: CGFloat, trailing: CGFloat, relayout: Bool) {
                slot = (leading, trailing)
                relayoutFlags.append(relayout)
            }
        }
        let split = LoomSplit(frame: NSRect(x: 0, y: 0, width: 550, height: 400))
        split.canChangeState = false
        let left = MockPane()
        let right = MockPane()
        for pane in [left, right] { pane.view.frame = CGRect(x: 0, y: 0, width: 200, height: 400) }
        split.insert(pane: left, min: 300, max: 350)
        split.insert(pane: right, min: 350)
        split.layoutSubtreeIfNeeded()
        right.relayoutFlags.removeAll()

        split.frame = NSRect(x: 0, y: 0, width: 580, height: 400)
        split.layoutSubtreeIfNeeded()
        XCTAssertEqual(right.relayoutFlags, [false])
        XCTAssertEqual(right.slot.0, 230, accuracy: 0.5)

        right.relayoutFlags.removeAll()
        split.layout()
        XCTAssertEqual(right.relayoutFlags, [true])
    }

    func testLiveResizeKeepsTrackingAreaAndDefersTooltipsUntilEnd() throws {
        let source = """
        HStack(spacing: 8) {
            Spacer()
            Text("Info").tooltip("Helpful tip").padding(8)
        }.fillWidth().fillHeight()
        """
        let view = try shown(openPage(source, width: 300, height: 100, encoded: true))
        view.updateTrackingAreas()

        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        let areasBefore = view.trackingAreas.filter { $0.owner === view }
        XCTAssertEqual(areasBefore.count, 1)
        let tipRectBefore = try XCTUnwrap(view.tooltips?.rects.first)

        view.viewWillStartLiveResize()
        for w in stride(from: CGFloat(301), through: 360, by: 1) {
            view.setFrameSize(NSSize(width: w, height: 100))
            view.updateNow()
            view.updateTrackingAreas()
        }
        let areasAfter = view.trackingAreas.filter { $0.owner === view }
        XCTAssertEqual(areasAfter.count, 1)
        XCTAssertTrue(try XCTUnwrap(areasAfter.first) === XCTUnwrap(areasBefore.first))
        XCTAssertEqual(view.tooltips?.rects.first, tipRectBefore)

        view.viewDidEndLiveResize()
        RunLoop.main.run(until: Date().addingTimeInterval(0.2))
        let tipRectAfter = try XCTUnwrap(view.tooltips?.rects.first)
        XCTAssertEqual(tipRectAfter.minX - tipRectBefore.minX, 60, accuracy: 0.5)
    }

    func testMovingToAnotherWindowDuringLiveResizeEndsIt() throws {
        let source = """
        state rows = []
        ScrollView {
            List(spacing: 0) {
                for row in rows key row.id {
                    Text(row.body).padding(h: 12, v: 8).fillWidth()
                }
            }
        }.fillWidth().fillHeight()
        """
        let rows: [Value] = (0 ..< 200).map { i in
            .record(["id": .string("r\(i)"), "body": .string("Message \(i) with enough words to wrap across lines when the window narrows")])
        }
        let view = try openPage(source, width: 300, height: 480, state: ["rows": .list(rows)], encoded: true)
        let window = ResizingWindow(view, style: [.titled, .resizable])
        defer { window.close() }
        view.updateNow()

        view.viewWillStartLiveResize()
        for w in stride(from: CGFloat(301), through: 340, by: 1) {
            view.setFrameSize(NSSize(width: w, height: 480))
            view.updateNow()
        }
        XCTAssertTrue(view.isLiveResizing)

        let other = keepWindow(frame: view.frame, style: [.titled, .resizable])
        window.contentView = nil
        other.contentView = view
        XCTAssertFalse(view.isLiveResizing)
        XCTAssertEqual(view.session.handle?.observe([.string("finishResize")])?.firstFlag, false)

        view.setFrameSize(NSSize(width: 320, height: 480))
        XCTAssertFalse(view.isLiveResizing)
        XCTAssertEqual(view.session.handle?.observe([.string("finishResize")])?.firstFlag, false)
    }

    func testLiveResizeSkipsRedundantNativeControlUpdates() throws {
        final class CountingControl: EmptyControl {
            var updates = 0
            override func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) { updates += 1 }
        }
        let source = """
        state title: string = "Hello"
        VStack(spacing: 8) {
            TextField(title).rich(["entities": []]).fillWidth().height(30)
            HStack {
                Spacer()
                Media("fixed").width(32).height(32)
            }.fillWidth()
            Media("flexible").fillWidth().height(40)
        }.fillWidth().padding(12)
        """
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        let field = CountingControl()
        let fixed = CountingControl()
        let flex = CountingControl()
        let ctx = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.textField], makeNativeControl: { _, _ in field })
        let frame = CGRect(x: 0, y: 0, width: 320, height: 200)
        let view = openPage(document: doc, context: ctx, frame: frame, media: { slot, _ in slot.image == "fixed" ? fixed : flex })
        let window = ResizingWindow(view, style: [.titled, .resizable])
        defer { window.close() }
        view.updateNow()
        for control in [field, fixed, flex] {
            XCTAssertGreaterThan(control.updates, 0)
            control.updates = 0
        }
        view.viewWillStartLiveResize()
        for w in stride(from: CGFloat(321), through: 350, by: 1) {
            view.setFrameSize(NSSize(width: w, height: 200))
            view.updateNow()
        }
        XCTAssertEqual(field.updates, 0)
        XCTAssertEqual(fixed.updates, 0)
        XCTAssertEqual(flex.updates, 30)
        XCTAssertEqual(field.view.frame.width, 350 - 24, accuracy: 0.5)

        set(view, "title", .string("Updated"))
        XCTAssertEqual(field.updates, 1)
        view.viewDidEndLiveResize()
    }

    #if DEBUG || LOOM_TEST_CLOCK
    @MainActor func testAnimatedChipAndItsHostedMediaStayTogetherThroughALiveResize() throws {
        let source = try Self.fixture("hosted-media-chips").replacingOccurrences(of: "width: 240", with: "width: 200")
        let doc = try Document(data: LoomCompiler.compile(source).encoded())
        let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 320, height: 480), media: { _, _ in EmptyControl(layerBacked: true, followsOpacity: true, followsMotion: true) }, rendersInitially: false)
        let window = ResizingWindow(frame: view.frame, style: [.titled, .resizable])
        defer { window.close() }
        view.renderer.space = LoomRasterSpace.of(window)
        window.contentView = view
        view.updateNow()
        let clock = view.frameClock
        clock.useManualTime(period: 1.0 / 120)
        func shownMidY(_ layer: CALayer) throws -> CGFloat {
            let root = try XCTUnwrap(view.layer)
            if let displayed = root.presentation() {
                let shown = try XCTUnwrap(layer.presentation())
                return shown.convert(shown.bounds, to: displayed).midY
            }
            var cursor: CALayer? = layer
            while let current = cursor, current !== root {
                XCTAssertNil(current.animation(forKey: "position"))
                XCTAssertNil(current.animation(forKey: "bounds"))
                cursor = current.superlayer
            }
            XCTAssertTrue(cursor === root)
            return layer.convert(layer.bounds, to: root).midY
        }
        func separation() throws -> CGFloat {
            let chip = try XCTUnwrap(view.attachmentLayer(id: "chip_heart"))
            let emoji = try XCTUnwrap(view.nativeView(id: "emoji_heart"))
            let ink = try XCTUnwrap(emoji.layer)
            XCTAssertTrue(emoji.isDescendant(of: view))
            let y = try ink.superlayer == nil ? emoji.convert(emoji.bounds, to: view).midY : shownMidY(ink)
            return try y - shownMidY(chip)
        }
        let rest = try separation()

        view.viewWillStartLiveResize()
        for step in 1...36 {
            let width = 320 + CGFloat(step) * 8
            view.setFrameSize(NSSize(width: width, height: 480))
            view.runtime.set("video", .double(Double(width) * 0.5625))
            view.updateNow()
            clock.advanceManual(to: clock.frameTarget + clock.framePeriod)
            XCTAssertEqual((try separation() - rest).rounded(), 0, "frame \(step)")
        }
        window.dragging = false
        view.viewDidEndLiveResize()
        let chip = try XCTUnwrap(view.attachmentLayer(id: "chip_heart"))
        XCTAssertNil(chip.animation(forKey: "position"))

        set(view, "video", .double(120))
        XCTAssertNotNil(view.attachmentLayer(id: "chip_heart")?.animation(forKey: "position"))
    }
    #endif
}
