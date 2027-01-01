import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
import LoomCoreAnimation
import LoomCoreAnimationCA
@testable import LoomUI

private final class HostedGlassView: LoomHostedGlass {
    let view = NSView()
    init() { view.wantsLayer = true }
    func update(_: LoomGlassSpec, size _: CGSize, transition _: LoomGlassTransition?) {}
}

private final class HostedGlassGroupView: LoomHostedGlassGroup {
    let view = NSView()
    init() { view.wantsLayer = true }
    func add(_ glass: LoomHostedGlass) { view.addSubview(glass.view) }
    func remove(_ glass: LoomHostedGlass) { glass.view.removeFromSuperview() }
    func setOrder(_: [LoomHostedGlass]) -> Bool { true }
    func place(_ glass: LoomHostedGlass, frame: CGRect, transition _: LoomGlassTransition?) -> [CALayer] {
        glass.view.frame = frame
        return glass.view.layer.map { [$0] } ?? []
    }
    func press(_: LoomHostedGlass, transform _: CATransform3D, spring _: LoomSpring?) {}
    func layout(size: CGSize) { view.frame.size = size }
}

final class RowPinsTests: LoomUITestCase {
    private func pair(_ pins: String, rows: Int = 40, media: LoomNativeControlFactory? = nil, source: String? = nil, width: CGFloat = 200) throws -> (list: LoomView, pins: LoomView, scroll: Element) {
        let frame = NSRect(x: 0, y: 0, width: width, height: 300)
        let rows = try source ?? Self.fixture("row-pin-source-list").replacingOccurrences(of: "__rows__", with: String(describing: rows))
        let list = LoomView(document: try LoomCompiler.compile(rows), frame: frame, trust: .app)
        let overlay = LoomView(document: try LoomCompiler.compile(pins), frame: frame, trust: .app)
        if let media { overlay.media = media }
        let window = makeWindow(frame: frame)
        let host = NSView(frame: frame)
        host.addSubview(list)
        host.addSubview(overlay)
        window.contentView = host
        windows.append(window)
        list.updateNow()
        overlay.updateNow()
        overlay.pinRows(to: list)
        return (list, overlay, try XCTUnwrap(list.firstScroll()))
    }

    private func y(_ id: String, in view: LoomView) throws -> CGFloat {
        let element = try XCTUnwrap(view.element(withId: id))
        XCTAssertNotEqual(element.style.rowPin, .null, id)
        return try XCTUnwrap(view.rustPage?.frame(of: id), id).minY
    }

    private func scroll(_ view: LoomView, _ scroll: Element, to offset: CGFloat) {
        view.scroll(scroll, by: offset - scroll.scrollOffset.y)
    }

    func testTheScrollThumbMovesWithTheRowsInEveryFrameOfAGlide() throws {
        let (list, _, scroll) = try pair(Self.fixture("row-pin-held-headers"), rows: 200)
        self.scroll(list, scroll, to: 5000)
        try fling(list, step: 24)
        let bar = try XCTUnwrap(list.scrollBar(of: scroll))
        var clock = list.layerScrollMotion.glideTime
        list.layerScrollMotion.now = { clock }
        func glide(_ steps: Int) -> Set<CGFloat> {
            Set((0..<steps).map { _ in
                clock += 1.0 / 120
                list.layerScrollMotion.tick(1.0 / 120)
                list.rustPage?.flushPendingSync()
                XCTAssertEqual(bar.indicator.frame, list.knob(scroll, at: scroll.scrollOffset.y))
                return scroll.scrollOffset.y
            })
        }
        XCTAssertGreaterThan(glide(20).count, 10)
        list.publish("rows", .list((-100 ..< 200).map { .int($0) }))
        list.updateNow()
        XCTAssertGreaterThan(glide(20).count, 10)
        list.releaseHeldPositionForNavigation(list.firstScroll())
        XCTAssertEqual(glide(2).count, 1)
    }

    func testAHeaderWaitsAtItsRowHoldsAtTheLineAndLeavesWithItsRows() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
        self.scroll(list, scroll, to: 0)
        XCTAssertEqual(try y("d0", in: pins), 8)
        XCTAssertEqual(try y("d1", in: pins), 500)
        self.scroll(list, scroll, to: 200)
        XCTAssertEqual(try y("d0", in: pins), 8)
        XCTAssertEqual(try y("d1", in: pins), 300)
        self.scroll(list, scroll, to: 490)
        XCTAssertEqual(try y("d0", in: pins), -10)
        XCTAssertEqual(try y("d1", in: pins), 10)
        self.scroll(list, scroll, to: 700)
        XCTAssertEqual(try y("d1", in: pins), 8)
        pins.updateNow()
        XCTAssertEqual(pins.runtime.value(of: "held"), .list([.string("d1")]))
    }

    func testRowsAvatarsAndDaysKeepTogetherThroughFastScrollsInBothDirections() throws {
        for (rows, raised) in [(8, false), (8, true), (40, false), (40, true)] {
            let list = ##"ScrollView { List(spacing: 0) { for i in range(\##(rows)) key i { ZStack { Rect().fill("#3388cc").frame(width: 40 + i, height: 50) if i % 3 == 1 { Rect().fill("#ff0000").frame(width: 100 + i, height: 50).aboveNatives() } }.frame(height: 50).fillWidth() }.rowHeight(50) } }.fillWidth().fillHeight()"##
            let overlay = ##"ZStack(alignment: .topLeading) { Rect().fill("#ffff00").frame(height: 20).fillWidth().rowPin(from: 2, to: 5, line: 8).id("day") Rect().fill("#00ff00").frame(width: 36, height: 36).rowPin(from: 3, to: 6, line: 8, edge: .bottom).id("photo") }.fillWidth().fillHeight()"##
            let (view, pins, scroll) = try pair(overlay, source: list)
            (view.aboveNativesInScrolls, view.mediaFollowsScroll, view.hostedViewsFollowScroll) = (raised, true, true)
            view.updateNow()
            let motion = view.layerScrollMotion, root = try XCTUnwrap(view.layer), middle = CGPoint(x: 100, y: 150)
            var clock = 1000.0, past = Set<Bool>(), turns = 0
            motion.now = { clock }
            func fills(_ layer: CALayer) -> [CALayer] { (layer.backgroundColor == nil ? [] : [layer]) + (layer.sublayers ?? []).flatMap(fills) }
            for turn in 0 ..< 200 {
                clock += 1.0 / 120
                let phase = turn % 25
                let speed = (turn / 25 % 2 == 0) == (phase < 17) ? -(20 + turn * 31 % 90) : 20 + turn * 17 % 90
                if phase < 20 { view.scrollWheel(with: wheel(dy: phase == 0 ? 0 : Int32(speed), phase: phase == 0 ? 1 : phase == 19 ? 4 : 2, at: clock), at: middle) }
                motion.tick(1.0 / 120)
                if turn % 3 == 2 { _ = view.rustPage?.cursor(at: middle, buttons: false, hidden: false, action: nil, link: false, field: false, selectable: false) }
                if turn % 11 == 10 { view.updateNow() }
                view.rustPage?.flushPendingSync()
                pins.rustPage?.flushPendingSync()
                let at = scroll.scrollPosition, name = "rows \(rows), raised \(raised), turn \(turn) at \(at)"
                if scroll.overscroll != 0 { past.insert(scroll.overscroll > 0) }
                var seen = Set<Int>()
                for layer in fills(try XCTUnwrap(view.rustPage?.shownContent)) where layer.bounds.height == 50 && layer.bounds.width < 150 {
                    let width = Int(layer.bounds.width), row = width < 100 ? width - 40 : width - 100
                    seen.insert(row)
                    XCTAssertEqual(layer.convert(CGPoint.zero, to: root).y, CGFloat(row * 50) - at, accuracy: 0.5, "\(name), row \(row)")
                }
                for row in 0 ..< rows where CGFloat(row * 50 + 50) > at && CGFloat(row * 50) < at + 300 { XCTAssertTrue(seen.contains(row), "\(name), row \(row) is missing") }
                XCTAssertEqual(try y("day", in: pins), min(max(100 - at, 8), 280 - at), accuracy: 0.5, "\(name), day")
                XCTAssertEqual(try y("photo", in: pins), max(150 - at, min(314 - at, 256)), accuracy: 0.5, "\(name), photo")
                if testRun?.failureCount ?? 0 > 0 { return }
                turns += 1
            }
            XCTAssertEqual(turns, 200)
            XCTAssertEqual(past, [true, false], "rows \(rows), raised \(raised)")
        }
    }

    private func directPins(_ pins: String, media: LoomNativeControlFactory? = nil, over direct: Bool = false, list source: String? = nil) throws -> (list: any LoomRowPinSource, pins: LoomMacPageView, page: LoomApplicationPage) {
        let frame = CGRect(x: 0, y: 0, width: 200, height: 300), window = makeWindow(frame: frame)
        windows.append(window)
        let rows = try source ?? Self.fixture("row-pin-source-list").replacingOccurrences(of: "__rows__", with: "40")
        let pages = try [(rows, direct), (Self.fixture(pins), true)].map { text, direct in
            var context = LoomUIContext(theme: .light, localize: { $0 })
            context.platform.directPage = direct ? nil : "off"
            let page = LoomApplicationPage(id: "page", document: try LoomCompiler.compile(text), context: context, initialState: [:], frame: frame, media: media, trust: .app)
            addTeardownBlock { page.page?.close() }
            window.contentView?.addSubview(page.platformView)
            page.startSources()
            page.platformView.updateNow()
            return page
        }
        let list = try XCTUnwrap(pages[0].platformView as? any LoomRowPinSource), pins = try XCTUnwrap(pages[1].platformView as? LoomMacPageView)
        XCTAssertEqual(list is LoomMacPageView, direct)
        pins.pinRows(to: list)
        return (list, pins, pages[1])
    }

    private func scroll(_ list: any LoomPageView, to offset: Int) {
        list.scrollPage(to: CGFloat(offset), animated: false)
        list.updateNow()
    }

    private final class MovingList: LoomListHost {
        let root: any LoomPageView
        var count = 40
        var rows: [AnyHashable: Element] { (0 ..< count).reduce(into: [:]) { $0[$1] = realizedRowElement(key: $1, forMotion: true) } }
        init(_ root: any LoomPageView) { self.root = root }
        func rowLocation(key: Int) -> (index: Int, count: Int, id: String)? { (key, count, "r\(key)") }
    }

    func testAnInsertedRowSlidesTheListAndItsPinsOnBothPages() throws {
        for direct in [false, true] {
            let (page, pins, _) = try directPins("row-pin-held-headers", over: direct, list: """
                state rows = range(40)
                ScrollView(anchor: .bottom) { List(spacing: 0) {
                    for row in rows key row { Rect().fill(.accent).frame(height: 25).fillWidth().id("r\\(row)") }
                } }.fillWidth().fillHeight()
                """)
            let list = MovingList(page), motion = LoomRowMotion(policy: .init(document: try LoomCompiler.compile(Self.fixture("row-motion-policy")))), moving = try XCTUnwrap(page as? any LoomMovingRows)
            let header = try XCTUnwrap(pins.attachmentLayer(id: "d3"))
            func top(_ layer: CALayer) -> CGFloat { layer.convert(layer.bounds, to: pins.layer).minY }
            XCTAssertEqual(list.realizedRowRect(key: 30)?.minY, 50)
            XCTAssertEqual(top(header), 50)
            pins.holdRowPins()
            motion.begin(view: page) { list.rows }
            list.count = 41
            page.rowSession?.set("rows", .list((0 ..< 41).map { .int($0) }))
            page.updateNow()
            motion.end(LoomRowMotionPlan(slides: true, fadeIn: [40]), view: page) { list.rows }
            pins.releaseRowPins(duration: 0.2)
            XCTAssertEqual(list.realizedRowRect(key: 30)?.minY, 25)
            let content = try XCTUnwrap(moving.movingScroll?.layers)
            XCTAssertFalse(content.isEmpty, "\(direct)")
            for layer in content {
                let slide = layer.animation(forKey: LoomRowMotion.positionKey) as? CABasicAnimation
                XCTAssertEqual((slide?.fromValue as? NSValue)?.pointValue.y, 25, "\(direct)")
            }
            let added = try XCTUnwrap(list.realizedRowElement(key: 40, forMotion: true))
            let shown = try XCTUnwrap(moving.layers(of: [added])(added).drawn)
            XCTAssertFalse(shown.isEmpty, "\(direct)")
            XCTAssertTrue(shown.allSatisfy { $0.animation(forKey: LoomRowMotion.fadeKey) != nil }, "\(direct)")
            XCTAssertEqual(top(header), 25)
            let carried = (header.animationKeys() ?? []).compactMap { header.animation(forKey: $0) as? CABasicAnimation }.first
            XCTAssertEqual((carried?.fromValue as? NSValue)?.pointValue.y, 25, "\(direct) \(header.animationKeys() ?? [])")
        }
    }

    func testDirectHeaderFollowsTheHistoryListAndReceivesClicks() throws {
        for direct in [false, true] {
            let (list, pins, page) = try directPins("row-pin-held-headers", over: direct)
            let first = try XCTUnwrap(pins.attachmentLayer(id: "d0")), second = try XCTUnwrap(pins.attachmentLayer(id: "d1"))
            func top(_ layer: CALayer) -> CGFloat { layer.convert(layer.bounds, to: pins.layer).minY }
            for (offset, y, next) in [(0, 8, 500), (200, 8, 300), (490, -10, 10)] {
                scroll(list, to: offset)
                XCTAssertEqual(top(first), CGFloat(y))
                XCTAssertEqual(top(second), CGFloat(next))
            }
            scroll(list, to: 700)
            pins.updateNow()
            XCTAssertEqual(page.value(of: "held"), .list([.string("d1")]))
            XCTAssertEqual(pins.interactiveRegion(at: CGPoint(x: 50, y: 15))?.id, "d1")
            XCTAssertNil(pins.interactiveRegion(at: CGPoint(x: 50, y: 60)))
            scroll(list, to: 100)
            pins.holdRowPins()
            list.rowSession?.set("rows", .list((-2 ..< 40).map { .int($0) }))
            list.updateNow()
            XCTAssertEqual(top(second), 400)
            pins.releaseRowPins(duration: 0.2)
            let moved = 600 - (list.pageScroll?.scrollOffset.y ?? 0)
            XCTAssertEqual(top(second), moved)
            XCTAssertEqual(second.animationKeys()?.contains { $0.hasPrefix("loom.rowPin.move") } ?? false, moved != 400)
            pins.pinRows(to: nil)
            XCTAssertTrue(list.rowPinFollowers.isEmpty)
        }
    }

    func testAPinSurvivesARenderAndTakesClicksWhereItIsDrawn() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
        self.scroll(list, scroll, to: 700)
        pins.runtime.set("held", .list([]))
        pins.updateNow()
        XCTAssertEqual(try y("d1", in: pins), 8)
        XCTAssertEqual(pins.interactiveElement(at: CGPoint(x: 50, y: 15))?.style.id, "d1")
        XCTAssertNil(pins.interactiveElement(at: CGPoint(x: 50, y: 60)))
        XCTAssertNil(pins.interactiveElement(at: CGPoint(x: 50, y: 2)))
    }

    func testAPlainContainerMovesWithEverythingInIt() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-container"))
        let area = try XCTUnwrap(pins.element(withId: "area")), plain = try XCTUnwrap(pins.element(withId: "plain"))
        XCTAssertNil(plain.renderObject)
        func check(_ top: CGFloat) throws {
            XCTAssertEqual(try y("pin", in: pins), top)
            XCTAssertEqual(pins.rect(of: area), CGRect(x: 5, y: top + 3, width: 40, height: 20))
            XCTAssertEqual(pins.rect(of: plain), CGRect(x: 0, y: top, width: 30, height: 10))
        }
        self.scroll(list, scroll, to: 0)
        try check(100)
        XCTAssertEqual(pins.interactiveElement(at: CGPoint(x: 10, y: 122))?.style.id, "area")
        self.scroll(list, scroll, to: 300)
        try check(8)
        pins.runtime.set("line", .int(48))
        pins.updateNow()
        try check(48)
        XCTAssertEqual(pins.interactiveElement(at: CGPoint(x: 10, y: 70))?.style.id, "area")
        XCTAssertNil(pins.interactiveElement(at: CGPoint(x: 10, y: 10)))
        self.scroll(list, scroll, to: 630)
        try check(-10)
    }

    func testPinsStayInPlaceWithoutAListToFollow() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
        self.scroll(list, scroll, to: 700)
        XCTAssertEqual(try y("d1", in: pins), 8)
        XCTAssertEqual(pins.interactiveElement(at: CGPoint(x: 50, y: 15))?.style.id, "d1")
        pins.pinRows(to: nil)
        XCTAssertEqual(try y("d1", in: pins), 0)
        XCTAssertEqual(pins.interactiveElement(at: CGPoint(x: 50, y: 5))?.style.id, "d3")
        pins.pinRows(to: list)
        XCTAssertEqual(try y("d1", in: pins), 8)
    }

    func testABottomPinAndASecondLevel() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-bottom-level"))
        self.scroll(list, scroll, to: 0)
        XCTAssertEqual(try y("photo", in: pins), 254)
        XCTAssertEqual(try y("topic", in: pins), 50)
        self.scroll(list, scroll, to: 400)
        XCTAssertEqual(try y("photo", in: pins), 207)
        XCTAssertEqual(try y("date", in: pins), 0)
        XCTAssertEqual(try y("topic", in: pins), 30)
    }

    func testPinsFollowRowsThatMoveAndAnimateFromWhereTheyWere() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
        self.scroll(list, scroll, to: 100)
        XCTAssertEqual(try y("d1", in: pins), 400)
        pins.holdRowPins()
        list.runtime.set("rows", .list((-2 ..< 40).map { .int($0) }))
        list.updateNow()
        let moved = 500 + 100 - scroll.scrollOffset.y
        XCTAssertEqual(try y("d1", in: pins), 400)
        pins.releaseRowPins(duration: 0.2)
        XCTAssertEqual(try y("d1", in: pins), moved)
        let layer = try XCTUnwrap(pins.rustPage?.pinnedLayer(of: XCTUnwrap(pins.element(withId: "d1"))))
        XCTAssertEqual(layer.animationKeys()?.contains { $0.hasPrefix("loom.rowPin.move") } ?? false, moved != 400)
    }

    func testAViewAddedWithAChangeTravelsWithItsRows() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-changing-run"))
        self.scroll(list, scroll, to: 0)
        pins.holdRowPins()
        list.runtime.set("rows", .list((0 ..< 40).filter { $0 != 3 }.map { .int($0) } + [.int(100)]))
        pins.runtime.set("split", .bool(true))
        list.updateNow()
        pins.updateNow()
        list.scroll(scroll, by: 30)
        pins.releaseRowPins(duration: 0.2)
        func start(_ id: String) throws -> CGFloat? {
            let layer = try XCTUnwrap(pins.rustPage?.pinnedLayer(of: XCTUnwrap(pins.element(withId: id))))
            let key = layer.animationKeys()?.first { $0.hasPrefix("loom.rowPin.move") }
            return key.flatMap { ((layer.animation(forKey: $0) as? CAKeyframeAnimation)?.values?.first as? NSValue)?.pointValue.y }
        }
        XCTAssertEqual(try y("part", in: pins), 90)
        XCTAssertEqual(try start("part"), 30)
        XCTAssertNil(try start("stranger"))
    }

    func testPinsReuseTheRowKeysUntilTheRowsChange() throws {
        let list = try loomView(Self.fixture("row-pin-key-indices"), width: 200, height: 300, trust: .app)
        list.updateNow(); XCTAssertTrue(adoptPlacedRows(list))
        let runtime = list.runtime
        func rows(_ index: Int) throws -> Element { try XCTUnwrap(runtime.lazyForEaches.dropFirst(index).first) }
        XCTAssertEqual(runtime.lazyIndex(of: .int(399), in: try rows(0)), 399)
        for count in [2_000, 20] {
            for _ in 0 ..< count { XCTAssertEqual(Set(runtime.rowKeys(try rows(0))).count, 400) }
        }
        XCTAssertEqual(runtime.lazyIndex(of: .int(0), in: try rows(1)), 0)
        runtime.set("salt", .int(1000))
        list.updateNow(); XCTAssertTrue(adoptPlacedRows(list))
        XCTAssertEqual(runtime.lazyIndex(of: .int(1000), in: try rows(1)), 0)

        guard case let .list(items)? = runtime.value(of: "rows") else { return XCTFail("no rows") }
        runtime.set("rows", .list([items[5]] + items.filter { $0 != items[5] }))
        list.updateNow(); XCTAssertTrue(adoptPlacedRows(list))
        XCTAssertEqual(runtime.lazyIndex(of: .int(5), in: try rows(0)), 0)
        XCTAssertEqual(runtime.lazyIndex(of: .int(0), in: try rows(0)), 1)
        XCTAssertTrue(runtime.moveRow(try rows(0), from: 0, to: 3))
        XCTAssertEqual(runtime.lazyIndex(of: .int(5), in: try rows(0)), 3)
    }

    func testDirectPinnedMediaMovesWithTheRows() throws {
        for direct in [false, true] {
            let photo = EmptyControl(layerBacked: true)
            let (list, pins, _) = try directPins("row-pin-hosted-view", media: { element, _ in element.style.image == "live:0" ? photo : EmptyControl(layerBacked: true) }, over: direct)
            XCTAssertTrue(photo.view.superview === pins)
            for offset in [0, 100, 200, 350] {
                scroll(list, to: offset)
                XCTAssertEqual(photo.view.frame.minY, try XCTUnwrap(pins.pageRect(id: "p0")).minY, accuracy: 0.5)
            }
        }
    }

    func testAHostedViewInAPinMovesWithItWhileTheListScrollsAndLoadsRows() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-hosted-view"), media: { _, _ in EmptyControl(layerBacked: true) })
        func check(_ note: String) throws {
            for photo in 0 ..< 2 {
                let view = try XCTUnwrap(pins.nativeView(for: try XCTUnwrap(pins.element(withId: "m\(photo)"))))
                XCTAssertEqual(view.frame.minY, try y("p\(photo)", in: pins), accuracy: 0.51, "\(note), photo \(photo)")
            }
        }
        for offset in stride(from: CGFloat(0), through: 420, by: 35) {
            self.scroll(list, scroll, to: offset)
            try check("scrolled to \(offset)")
        }
        list.publish("rows", .list((-20 ..< 40).map { .int($0) }))
        list.updateNow()
        try check("older rows loaded")
        self.scroll(list, scroll, to: scroll.scrollOffset.y - 60)
        try check("scrolled after loading")
        hold(LoomView.framesIgnoreOcclusion, true) { LoomView.framesIgnoreOcclusion = $0 }
        try fling(list, step: -24)
        XCTAssertNotNil(list.glidePath(of: scroll))
        try check("in a fling")
        pins.window?.displayIfNeeded()
        CATransaction.flush()
        for photo in 0 ..< 2 {
            let pin = try XCTUnwrap(pins.element(withId: "p\(photo)")?.renderObject as? CALayer)
            let hosted = try XCTUnwrap(pins.nativeView(for: try XCTUnwrap(pins.element(withId: "m\(photo)"))).flatMap { $0.layer })
            let track = try XCTUnwrap(pin.animation(forKey: "loom.rowPin.glide") as? CAKeyframeAnimation)
            let copy = try XCTUnwrap(hosted.animation(forKey: "loom.rowPin.glide") as? CAKeyframeAnimation)
            XCTAssertEqual(track.values as? [NSValue], copy.values as? [NSValue])
            let down = try XCTUnwrap(hosted.superlayer).convert(CGPoint(x: 0, y: 1), from: pin.superlayer).y - (try XCTUnwrap(hosted.superlayer)).convert(CGPoint.zero, from: pin.superlayer).y
            XCTAssertEqual(down, 1, accuracy: 0.001)
        }
    }

    func testPinsKeepTheListOnItsFastScrollPath() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
        for step in 0 ..< 6 { self.scroll(list, scroll, to: 200 + CGFloat(step)) }
        XCTAssertTrue(list.scrollAppliedWithinListWindow)
        XCTAssertEqual(try y("d0", in: pins), 8)
        XCTAssertEqual(try y("d1", in: pins), 295)
    }

    func testDuringAFlingTheRenderServerKeepsEveryPinWhereTheRulePutsIt() throws {
        hold(LoomView.framesIgnoreOcclusion, true) { LoomView.framesIgnoreOcclusion = $0 }
        for (start, step) in [(CGFloat(60), CGFloat(-24)), (1400, 24)] {
            let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
            self.scroll(list, scroll, to: start)
            try fling(list, step: step)
            let glide = try XCTUnwrap(list.glidePath(of: scroll))
            let travel = (try XCTUnwrap(glide.offsets.last)) - (try XCTUnwrap(glide.offsets.first))
            XCTAssertGreaterThan(abs(travel), 200)
            var moving = 0
            for day in 0 ..< 4 {
                let layer = try XCTUnwrap(pins.element(withId: "d\(day)")?.renderObject as? CALayer)
                let model = try y("d\(day)", in: pins)
                let start = CGFloat(day) * 500
                let end = start + 500
                let track = layer.animation(forKey: "loom.rowPin.glide") as? CAKeyframeAnimation
                let shift = (layer.animation(forKey: "loom.rowPin.glide.shift") as? CABasicAnimation)?.fromValue as? NSValue
                if track != nil { moving += 1 }
                for (time, offset) in zip(glide.times, glide.offsets) {
                    let at = scroll.scrollOffset.y + offset
                    let shown = model + (track.map { value(of: $0, at: time) } ?? 0) + (shift?.pointValue.y ?? 0)
                    XCTAssertEqual(shown, min(max(8, start - at), end - 20 - at), accuracy: 0.51, "day \(day) at \(at)")
                }
            }
            XCTAssertGreaterThan(moving, 0)
        }
    }

    func testDuringAnAnimatedJumpEveryPinFollowsTheRowsAndStopsWhenTheJumpIsCaught() throws {
        for timing in [LoomTiming.named("easeOut"), nil] {
            let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
            self.scroll(list, scroll, to: 1200)
            list.scroll(scroll, toOffset: 300, animated: true, duration: 0.4, timing: timing)
            let content = try XCTUnwrap(scroll.renderObject as? ScrollLayer).content
            let flight = try XCTUnwrap(content.animationKeys()?.compactMap { content.animation(forKey: $0) as? CABasicAnimation }.first)
            let from = try XCTUnwrap((flight.fromValue as? NSValue)?.pointValue.y)
            let layer = try XCTUnwrap(pins.element(withId: "d1")?.renderObject as? CALayer)
            let track = try XCTUnwrap(layer.animation(forKey: "loom.rowPin.glide") as? CAKeyframeAnimation)
            let model = try y("d1", in: pins)
            for step in 0 ... 20 {
                let elapsed = flight.duration * Double(step) / 20
                let at = 300 - from * CGFloat(1 - LoomResidualCurve.progress(flight, elapsed: elapsed))
                XCTAssertEqual(model + value(of: track, at: flight.beginTime + elapsed), min(max(8, 500 - at), 980 - at), accuracy: 4, "\(elapsed)")
            }
            pins.runtime.set("held", .list([]))
            pins.updateNow()
            XCTAssertEqual((layer.animation(forKey: "loom.rowPin.glide") as? CAKeyframeAnimation)?.beginTime, track.beginTime)
            XCTAssertNil(layer.animation(forKey: "loom.rowPin.glide.shift"))
            list.scrollByUser(scroll, by: 0)
            XCTAssertNil(layer.animation(forKey: "loom.rowPin.glide"))
            let offset = scroll.scrollOffset.y
            XCTAssertEqual(try y("d1", in: pins), min(max(8, 500 - offset), 980 - offset), accuracy: 0.51)
        }
    }

    private func value(of track: CAKeyframeAnimation, at time: TimeInterval) -> CGFloat {
        let values = (track.values as? [NSValue])?.map(\.pointValue.y) ?? []
        let times = track.keyTimes?.map(\.doubleValue) ?? []
        guard values.count == times.count, let first = values.first, let last = values.last else { return .nan }
        let progress = track.duration > 0 ? (time - track.beginTime) / track.duration : 1
        guard progress > 0 else { return first }
        guard let next = times.firstIndex(where: { $0 >= progress }), next > 0 else { return last }
        let part = (progress - times[next - 1]) / max(times[next] - times[next - 1], 1e-12)
        return values[next - 1] + (values[next] - values[next - 1]) * CGFloat(part)
    }

    func testTheDocumentHearsWhichViewsFloatHowFarAndWhenOneIsGone() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-fast-scroll"))
        func log() throws -> [String] {
            defer { pins.runtime.set("log", .list([])) }
            return try XCTUnwrap(pins.runtime.value(of: "log")?.asList).compactMap(\.asString)
        }
        self.scroll(list, scroll, to: 6)
        XCTAssertEqual(try log(), ["d0 true false"])
        self.scroll(list, scroll, to: 14)
        XCTAssertEqual(try log(), ["d0 true true"])
        self.scroll(list, scroll, to: 505)
        XCTAssertEqual(try log(), ["d0 false false", "d1 true false"])
        pins.runtime.set("days", .list([.int(0)]))
        pins.updateNow()
        XCTAssertEqual(try log(), ["d1 false false"])
    }

    func testAHeaderMayChangeTheRowsWhileItHearsThatItFloats() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-reentrant-held"))
        var heard: [String] = []
        pins.onEmit = { name, arguments in
            guard name == "held", let id = arguments.first?.asString else { return }
            heard.append(id)
            list.publish("rows", .list((0 ..< 41 + heard.count).map { .int($0) }))
            list.updateNow()
        }
        self.scroll(list, scroll, to: 200)
        self.scroll(list, scroll, to: 700)
        XCTAssertEqual(heard, ["d0", "d0", "d1"])
        XCTAssertEqual(try y("d1", in: pins), 8)
    }

    func testAnEmitCanDisconnectTheSourceDuringPlacement() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-reentrant-held"))
        self.scroll(list, scroll, to: 450)
        let layer = try XCTUnwrap(pins.rustPage?.pinnedLayer(of: XCTUnwrap(pins.element(withId: "d1"))))
        pins.onEmit = { [weak pins] name, _ in
            if name == "held" { pins?.pinRows(to: nil) }
        }
        self.scroll(list, scroll, to: 700)
        XCTAssertNil(pins.rowPinSource)
        XCTAssertEqual(try y("d1", in: pins), 0)
        XCTAssertEqual(layer.transform.m42, 0)
        pins.onEmit = nil
        pins.pinRows(to: list)
        XCTAssertEqual(try y("d1", in: pins), 8)
    }

    func testAScrollPresentsThePendingColorOfThePin() throws {
        let (list, pins, scroll) = try pair("""
        state green = false
        ZStack(alignment: .topLeading) {
            Rect().frame(height: 20).fillWidth().fill(green ? "#00ff00" : "#ff0000").rowPin(from: 1, until: nil, line: 8).id("pin")
        }.fillWidth().fillHeight()
        """)
        func contains(_ color: [CGFloat], in layer: CALayer) -> Bool {
            layer.backgroundColor?.components == color || layer.sublayers?.contains { contains(color, in: $0) } == true
        }
        XCTAssertTrue(contains([1, 0, 0, 1], in: try XCTUnwrap(pins.rustPage?.shownContent)))
        pins.runtime.set("green", .bool(true))
        self.scroll(list, scroll, to: 150)
        XCTAssertTrue(contains([0, 1, 0, 1], in: try XCTUnwrap(pins.rustPage?.shownContent)))
        XCTAssertEqual(try y("pin", in: pins), 8)
    }

    func testAPinUsesTheScrollOfTheFittingAlternative() throws {
        let source = try Self.fixture("scroll-target-width").replacingOccurrences(of: "Rect().frame(height: 900)", with: """
        List(spacing: 0) { for row in range(40) key row { Rect().frame(height: 50).fillWidth() }.rowHeight(50) }
        """)
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"), source: source, width: 400)
        let selected = try XCTUnwrap(pins.plugin(LoomRowPins.self)?.changes.sourceScroll)
        XCTAssertTrue(list.rustPage?.pinScroll(selected)?.element === scroll)
        let top = try y("d1", in: pins)
        self.scroll(list, scroll, to: 160)
        XCTAssertEqual(try y("d1", in: pins), top - 160)
    }

    func testTheTopicReleasesFromItsHeldLeaderOverTheRequestedDuration() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-leader-switch"))
        self.scroll(list, scroll, to: 440)
        pins.holdRowPins()
        self.scroll(list, scroll, to: 460)
        XCTAssertEqual(try y("topic", in: pins), 28)
        pins.releaseRowPins(duration: 0.2)
        XCTAssertEqual(try y("topic", in: pins), 60)
        let layer = try XCTUnwrap(pins.rustPage?.pinnedLayer(of: XCTUnwrap(pins.element(withId: "topic"))))
        let key = try XCTUnwrap(layer.animationKeys()?.first { $0.hasPrefix("loom.rowPin.move") })
        let track = try XCTUnwrap(layer.animation(forKey: key) as? CAKeyframeAnimation)
        XCTAssertEqual(track.values?.compactMap { ($0 as? NSValue)?.pointValue.y }, [-32, 0])
        XCTAssertEqual(track.duration, 0.2)
    }

    func testAReleaseBeforeListLayoutKeepsItsNativeTransition() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
        self.scroll(list, scroll, to: 300)
        let plugin = try XCTUnwrap(pins.plugin(LoomRowPins.self))
        var time = Date().timeIntervalSince1970 + 1
        pins.rustPage?.clock = { time }
        XCTAssertEqual(try y("d1", in: pins), 200)
        pins.holdRowPins()
        var rows = Array(0..<40)
        rows.swapAt(10, 11)
        list.runtime.set("rows", .list(rows.map(Value.int)))
        pins.releaseRowPins(duration: 0.2, timing: CAMediaTimingFunction(name: .linear))
        XCTAssertTrue(plugin.changes.pendingRelease)
        XCTAssertNotNil(plugin.transition)
        time += 0.1
        let before = CACurrentMediaTime()
        list.updateNow()
        let after = CACurrentMediaTime()
        XCTAssertFalse(plugin.changes.pendingRelease)
        XCTAssertNil(plugin.transition)
        XCTAssertEqual(try y("d1", in: pins), 250)
        let layer = try XCTUnwrap(pins.rustPage?.pinnedLayer(of: XCTUnwrap(pins.element(withId: "d1"))))
        let key = try XCTUnwrap(layer.animationKeys()?.first { $0.hasPrefix("loom.rowPin.move") })
        let track = try XCTUnwrap(layer.animation(forKey: key) as? CAKeyframeAnimation)
        XCTAssertEqual(track.values?.compactMap { ($0 as? NSValue)?.pointValue.y }, [-50, 0])
        XCTAssertEqual(track.duration, 0.2)
        let start = layer.convertTime(track.beginTime, to: nil)
        XCTAssertGreaterThanOrEqual(start + 0.1, before - 0.001)
        XCTAssertLessThanOrEqual(start + 0.1, after + 0.001)
        let middle = LoomLayerPresentation.geometry(of: layer, at: start + 0.1)
        XCTAssertEqual(250 + middle.position.y - layer.position.y, 225, accuracy: 0.01)
        XCTAssertEqual(LoomLayerPresentation.geometry(of: layer, at: start + 0.201).position.y, layer.position.y, accuracy: 0.01)
    }

    func testAViewSlidesWhenItPassesFromOneLeaderToTheNext() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-leader-switch"))
        self.scroll(list, scroll, to: 440)
        XCTAssertEqual(try y("topic", in: pins), 28)
        let layer = try XCTUnwrap(pins.rustPage?.pinnedLayer(of: XCTUnwrap(pins.element(withId: "topic"))))
        XCTAssertNil(layer.animationKeys())
        self.scroll(list, scroll, to: 460)
        XCTAssertEqual(try y("topic", in: pins), 60)
        let slide = try XCTUnwrap(layer.animationKeys()?.compactMap { layer.animation(forKey: $0) as? CABasicAnimation }.first)
        XCTAssertEqual((slide.fromValue as? NSValue)?.pointValue.y, 28 - 60)
        XCTAssertEqual(slide.duration, 0.35)
        layer.removeAllAnimations()
        hold(LoomStandardLibrary.reduceMotionOverride, true) { LoomStandardLibrary.reduceMotionOverride = $0 }
        self.scroll(list, scroll, to: 440)
        XCTAssertEqual(try y("topic", in: pins), 28)
        XCTAssertNil(layer.animationKeys())
        pins.holdRowPins()
        self.scroll(list, scroll, to: 460)
        pins.releaseRowPins(duration: 0.2)
        XCTAssertEqual(try y("topic", in: pins), 60)
        XCTAssertNil(layer.animationKeys())
    }

    func testTheDocumentHearsWhenTheListScrollsAndRests() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-motion-notices"))
        for step in 1 ... 5 { self.scroll(list, scroll, to: CGFloat(step * 10)) }
        XCTAssertEqual(pins.runtime.value(of: "log"), .list([.bool(true)]))
        awaitMain(after: 0.4)
        XCTAssertEqual(pins.runtime.value(of: "log"), .list([.bool(true), .bool(false)]))
    }

    func testAPinWithoutItsRowsStaysOutOfSightAndTheModifierNeedsAFirstRow() throws {
        let (_, pins, _) = try pair("ZStack { Rect().frame(height: 20).fillWidth().rowPin(from: 999).id(\"lost\") }.fillWidth().fillHeight()")
        XCTAssertLessThan(try y("lost", in: pins), -1000)
        XCTAssertThrowsError(try LoomCompiler.compile("Rect().rowPin(to: 3)"))
        XCTAssertThrowsError(try LoomCompiler.compile("Rect().rowPin(from: 1, to: 3, until: 4)"))
        XCTAssertThrowsError(try LoomCompiler.compile("Rect().rowPin(from: 3, edge: .leading)"))
    }

    func testRowsArrivingWithoutMovementDoNotStartRowPinScroll() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-motion-notices"))
        list.applyScroll(scroll)
        XCTAssertEqual(pins.runtime.value(of: "log"), .list([]))
        list.publish("rows", .list((0 ..< 60).map { .int($0) }))
        list.updateNow()
        list.applyScroll(scroll)
        XCTAssertEqual(pins.runtime.value(of: "log"), .list([]))
        self.scroll(list, scroll, to: 10)
        XCTAssertEqual(pins.runtime.value(of: "log"), .list([.bool(true)]))
        awaitMain(after: 0.4)
        XCTAssertEqual(pins.runtime.value(of: "log"), .list([.bool(true), .bool(false)]))
    }

    func testOnlyGlassInsideAPinLeavesItsGroup() throws {
        let document = try LoomCompiler.compile(Self.fixture("row-pin-grouped-glass"))
        func grouped() throws -> [String] {
            var context = LoomUIContext(theme: .light, localize: { $0 })
            context.makeGlass = { _ in HostedGlassView() }
            context.makeGlassGroup = { _ in HostedGlassGroupView() }
            let frame = NSRect(x: 0, y: 0, width: 200, height: 300)
            let view = LoomView(document: document, context: context, frame: frame, trust: .app)
            keepWindow(view, frame: frame)
            view.updateNow()
            var found: [String] = []
            for id in ["date", "field", "button"] {
                let layer = try XCTUnwrap(view.element(withId: id)?.renderObject as? LoomLayer)
                if try XCTUnwrap(layer.surface?.hostedGlass).group != nil { found.append(id) }
            }
            return found
        }
        XCTAssertEqual(try grouped(), ["field", "button"])
    }
}
