import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
import LoomCoreAnimation
import LoomCoreAnimationCA
@testable import LoomUI

final class RowPinsTests: LoomUITestCase {
    private func pair(_ pins: String, rows: Int = 40, media: LoomNativeControlFactory? = nil, source: String? = nil, width: CGFloat = 200) throws -> (list: LoomMacPageView, pins: LoomMacPageView, scroll: Element) {
        let frame = NSRect(x: 0, y: 0, width: width, height: 300)
        let rows = try source ?? Self.fixture("row-pin-source-list").replacingOccurrences(of: "__rows__", with: String(describing: rows))
        let list = openPage(document: try LoomCompiler.compile(rows), frame: frame, trust: .app)
        let overlay = openPage(document: try LoomCompiler.compile(pins), frame: frame, media: media, trust: .app)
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

    private func y(_ id: String, in view: LoomMacPageView) throws -> CGFloat {
        let element = try XCTUnwrap(view.element(id: id))
        XCTAssertTrue(element.style.hasRowPin, id)
        return try XCTUnwrap(view.pageRect(id: id), id).minY
    }

    private func scroll(_ view: LoomMacPageView, _ scroll: Element, to offset: CGFloat) {
        view.scroll(scroll, toOffset: offset)
    }

    private func fling(_ view: LoomMacPageView, step: Int32) -> Double {
        let start = Date().timeIntervalSince1970
        for i in 0...11 {
            let time = Double(i) / 120
            let phase: Int64 = i == 0 ? 128 : i == 1 ? 1 : i == 11 ? 4 : 2
            let input = wheel(dy: i == 0 || i == 11 ? 0 : step, phase: phase, at: CACurrentMediaTime() + time)
            view.scrollWheel(with: input, at: CGPoint(x: 100, y: 100))
            _ = view.display.advance(to: start + time)
        }
        return start + 11.0 / 120
    }

    func testTheScrollThumbMovesWithTheRowsInEveryFrameOfAGlide() throws {
        let source = try Self.fixture("row-pin-source-list").replacingOccurrences(of: "__rows__", with: "200").replacingOccurrences(of: "Rect()", with: "Rect().fill(.accent)")
        let (list, _, scroll) = try pair(Self.fixture("row-pin-held-headers"), source: source)
        self.scroll(list, scroll, to: 5000)
        var clock = fling(list, step: 24)
        func glide(_ steps: Int) throws -> Set<CGFloat> {
            var positions = Set<CGFloat>()
            for _ in 0..<steps {
                clock += 1.0 / 120
                _ = list.display.advance(to: clock)
                let current = try XCTUnwrap(list.pageScroll)
                var stack = [try XCTUnwrap(list.layer)], bars: [CALayer] = []
                while let layer = stack.popLast() {
                    if layer.bounds.width > 0, layer.bounds.width < 15 { bars.append(layer) }
                    stack += layer.sublayers ?? []
                }
                let bar = try XCTUnwrap(bars.first, "offset \(current.scrollOffset), width \(current.frame.width)")
                let travel = current.frame.height - bar.frame.height
                XCTAssertEqual(bar.frame.midY, bar.frame.height / 2 + current.scrollOffset.y / current.maxScrollOffset * travel, accuracy: 1)
                positions.insert(current.scrollOffset.y)
            }
            return positions
        }
        XCTAssertGreaterThan(try glide(20).count, 10)
        set(list, "rows", .list((-100 ..< 200).map { .int($0) }))
        XCTAssertGreaterThan(try glide(20).count, 10)
        list.stopScroll(in: "")
        XCTAssertEqual(try glide(2).count, 1)
    }

    func testRowsAvatarsAndDaysKeepTogetherThroughFastScrollsInBothDirections() throws {
        for (rows, raised) in [(8, false), (8, true), (40, false), (40, true)] {
            let list = ##"ScrollView { List(spacing: 0) { for i in range(\##(rows)) key i { ZStack { Rect().fill("#3388cc").frame(width: 40 + i, height: 50) if i % 3 == 1 { Rect().fill("#ff0000").frame(width: 100 + i, height: 50).aboveNatives() } }.frame(height: 50).fillWidth() }.rowHeight(50) } }.fillWidth().fillHeight()"##
            let overlay = ##"ZStack(alignment: .topLeading) { Rect().fill("#ffff00").frame(height: 20).fillWidth().rowPin(from: 2, to: 5, line: 8).id("day") Rect().fill("#00ff00").frame(width: 36, height: 36).rowPin(from: 3, to: 6, line: 8, edge: .bottom).id("photo") }.fillWidth().fillHeight()"##
            let (view, pins, _) = try pair(overlay, source: list)
            view.aboveNativesInScrolls = raised
            view.updateNow()
            let root = try XCTUnwrap(view.layer), middle = CGPoint(x: 100, y: 150)
            var clock = Date().timeIntervalSince1970, past = Set<Bool>(), turns = 0
            func fills(_ layer: CALayer) -> [CALayer] { (layer.backgroundColor == nil ? [] : [layer]) + (layer.sublayers ?? []).flatMap(fills) }
            for turn in 0 ..< 200 {
                clock += 1.0 / 120
                let phase = turn % 25
                let speed = (turn / 25 % 2 == 0) == (phase < 17) ? -(70 + turn * 31 % 90) : 70 + turn * 17 % 90
                if phase < 20 { view.scrollWheel(with: wheel(dy: phase == 0 ? 0 : Int32(speed), phase: phase == 0 ? 1 : phase == 19 ? 4 : 2, at: CACurrentMediaTime() + Double(turn) / 120), at: middle) }
                _ = view.display.advance(to: clock)
                view.notePinnedRowsRendered()
                if turn % 3 == 2 { _ = view.interactiveRegion(at: middle) }
                if turn % 11 == 10 { view.updateNow() }
                let scroll = try XCTUnwrap(view.firstScroll()), at = scroll.scrollPosition, name = "rows \(rows), raised \(raised), turn \(turn) at \(at)"
                if scroll.overscroll != 0 { past.insert(scroll.overscroll > 0) }
                var seen = Set<Int>()
                for layer in fills(root) where layer.bounds.height == 50 && layer.bounds.width < 150 {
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

    func testAnInsertedRowSlidesTheListAndItsPinsOnTheDirectPage() throws {
        let (page, pins, _) = try pair(Self.fixture("row-pin-held-headers"), source: """
            state rows = range(40)
            ScrollView(anchor: .bottom) { List(spacing: 0) {
                for row in rows key row { Rect().fill(.accent).frame(height: 25).fillWidth().id("r\\(row)") }
            } }.fillWidth().fillHeight()
            """)
        let list = MovingList(page), motion = LoomRowMotion(policy: .init(document: try LoomCompiler.compile(Self.fixture("row-motion-policy"))))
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
        let content = try XCTUnwrap(page.movingScroll()?.layers)
        XCTAssertFalse(content.isEmpty)
        for layer in content {
            let slide = layer.animation(forKey: LoomRowMotion.positionKey) as? CABasicAnimation
            XCTAssertEqual((slide?.fromValue as? NSValue)?.pointValue.y, 25)
        }
        let added = try XCTUnwrap(list.realizedRowElement(key: 40, forMotion: true))
        let shown = try XCTUnwrap(page.layers(of: added)?.drawn)
        XCTAssertFalse(shown.isEmpty)
        XCTAssertTrue(shown.allSatisfy { $0.animation(forKey: LoomRowMotion.fadeKey) != nil })
        XCTAssertEqual(top(header), 25)
        let carried = (header.animationKeys() ?? []).compactMap { header.animation(forKey: $0) as? CABasicAnimation }.first
        XCTAssertEqual((carried?.fromValue as? NSValue)?.pointValue.y, 25, "\(header.animationKeys() ?? [])")
    }

    func testDirectHeaderFollowsTheHistoryListAndReceivesClicks() throws {
        let (list, pins, _) = try pair(Self.fixture("row-pin-held-headers"))
        let first = try XCTUnwrap(pins.attachmentLayer(id: "d0")), second = try XCTUnwrap(pins.attachmentLayer(id: "d1"))
        func top(_ layer: CALayer) -> CGFloat { layer.convert(layer.bounds, to: pins.layer).minY }
        for (offset, y, next) in [(0, 8, 500), (200, 8, 300), (490, -10, 10)] {
            scroll(list, to: offset)
            XCTAssertEqual(top(first), CGFloat(y))
            XCTAssertEqual(top(second), CGFloat(next))
        }
        scroll(list, to: 700)
        pins.updateNow()
        XCTAssertEqual(pins.value(of: "held"), .list([.string("d1")]))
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

    func testAPlainContainerMovesWithEverythingInIt() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-container"))
        XCTAssertNotNil(pins.element(id: "plain"))
        XCTAssertNil(pins.mountedLayer("plain"))
        func check(_ top: CGFloat) throws {
            XCTAssertEqual(try y("pin", in: pins), top)
            XCTAssertEqual(pins.pageRect(id: "area"), CGRect(x: 5, y: top + 3, width: 40, height: 20))
            XCTAssertEqual(pins.pageRect(id: "plain"), CGRect(x: 0, y: top, width: 30, height: 10))
        }
        self.scroll(list, scroll, to: 0)
        try check(100)
        XCTAssertEqual(pins.interactiveRegion(at: CGPoint(x: 10, y: 122))?.id, "area")
        self.scroll(list, scroll, to: 300)
        try check(8)
        pins.runtime.set("line", .int(48))
        pins.updateNow()
        try check(48)
        XCTAssertEqual(pins.interactiveRegion(at: CGPoint(x: 10, y: 70))?.id, "area")
        XCTAssertNil(pins.interactiveRegion(at: CGPoint(x: 10, y: 10)))
        self.scroll(list, scroll, to: 630)
        try check(-10)
    }

    func testPinsFollowRowsThatMoveAndAnimateFromWhereTheyWere() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
        self.scroll(list, scroll, to: 100)
        XCTAssertEqual(try y("d1", in: pins), 400)
        pins.holdRowPins()
        list.runtime.set("rows", .list((-2 ..< 40).map { .int($0) }))
        list.updateNow()
        let moved = 500 + 100 - (try XCTUnwrap(list.pageScroll)).scrollOffset.y
        XCTAssertEqual(try y("d1", in: pins), 400)
        pins.releaseRowPins(duration: 0.2)
        XCTAssertEqual(try y("d1", in: pins), moved)
        let layer = try XCTUnwrap(pins.attachmentLayer(id: "d1"))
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
            let layer = try XCTUnwrap(pins.attachmentLayer(id: id))
            let key = layer.animationKeys()?.first { $0.hasPrefix("loom.rowPin.move") }
            return key.flatMap { ((layer.animation(forKey: $0) as? CAKeyframeAnimation)?.values?.first as? NSValue)?.pointValue.y }
        }
        XCTAssertEqual(try y("part", in: pins), 90)
        XCTAssertEqual(try start("part"), 30)
        XCTAssertNil(try start("stranger"))
    }

    func testDirectPinnedMediaMovesWithTheRows() throws {
        let photo = EmptyControl(layerBacked: true)
        let (list, pins, _) = try pair(Self.fixture("row-pin-hosted-view"), media: { element, _ in element.image == "live:0" ? photo : EmptyControl(layerBacked: true) })
        XCTAssertTrue(photo.view.superview === pins)
        for offset in [0, 100, 200, 350] {
            scroll(list, to: offset)
            XCTAssertEqual(photo.view.frame.minY, try XCTUnwrap(pins.pageRect(id: "p0")).minY, accuracy: 0.5)
        }
    }

    func testAHostedViewInAPinMovesWithItWhileTheListScrollsAndLoadsRows() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-hosted-view"), media: { _, _ in EmptyControl(layerBacked: true) })
        func check(_ note: String) throws {
            for photo in 0 ..< 2 {
                let view = try XCTUnwrap(pins.nativeView(id: "m\(photo)"))
                XCTAssertEqual(view.frame.minY, try y("p\(photo)", in: pins), accuracy: 0.51, "\(note), photo \(photo)")
            }
        }
        for offset in stride(from: CGFloat(0), through: 420, by: 35) {
            self.scroll(list, scroll, to: offset)
            try check("scrolled to \(offset)")
        }
        list.set("rows", .list((-20 ..< 40).map { .int($0) }))
        list.updateNow()
        try check("older rows loaded")
        self.scroll(list, scroll, to: try XCTUnwrap(list.pageScroll).scrollOffset.y - 60)
        try check("scrolled after loading")
        let start = fling(list, step: -24)
        var offsets = Set<CGFloat>()
        for tick in 1...30 {
            _ = list.display.advance(to: start + Double(tick) / 120)
            offsets.insert(try XCTUnwrap(list.pageScroll).scrollOffset.y)
            try check("in a fling at frame \(tick)")
        }
        XCTAssertGreaterThan(offsets.count, 1)
    }

    func testPinsKeepTheListOnItsFastScrollPath() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
        for step in 0 ..< 6 { self.scroll(list, scroll, to: 200 + CGFloat(step)) }
        XCTAssertEqual(try y("d0", in: pins), 8)
        XCTAssertEqual(try y("d1", in: pins), 295)
    }

    func testDuringAFlingTheRenderServerKeepsEveryPinWhereTheRulePutsIt() throws {
        for (start, step) in [(CGFloat(60), Int32(-24)), (1400, 24)] {
            let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
            self.scroll(list, scroll, to: start)
            let clock = fling(list, step: step)
            let from = try XCTUnwrap(list.pageScroll).scrollOffset.y
            for tick in 1...120 {
                _ = list.display.advance(to: clock + Double(tick) / 120)
                list.notePinnedRowsRendered()
                let at = try XCTUnwrap(list.pageScroll).scrollOffset.y
                for day in 0..<4 {
                    let layer = try XCTUnwrap(pins.attachmentLayer(id: "d\(day)"))
                    let shown = layer.convert(layer.bounds, to: pins.layer).minY
                    let start = CGFloat(day) * 500
                    XCTAssertEqual(shown, min(max(8, start - at), start + 480 - at), accuracy: 0.51, "day \(day) at \(at)")
                }
            }
            XCTAssertGreaterThan(abs(try XCTUnwrap(list.pageScroll).scrollOffset.y - from), 200)
        }
    }

    func testDuringAnAnimatedJumpEveryPinFollowsTheRowsAndStopsWhenTheJumpIsCaught() throws {
        hold(LoomFrameClock.assumeVisible, true) { LoomFrameClock.assumeVisible = $0 }
        for timing in [LoomTiming.named("easeOut"), nil] {
            let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
            self.scroll(list, scroll, to: 1200)
            let start = Date().timeIntervalSince1970
            list.jumpRows(in: "", to: 300, duration: 0.4, timing: timing)
            list.updateNow()
            var positions = Set<CGFloat>()
            for tick in 0...20 {
                _ = list.display.advance(to: start + Double(tick) / 60)
                list.notePinnedRowsRendered()
                let at = try XCTUnwrap(list.pageScroll).scrollOffset.y
                positions.insert(at)
                XCTAssertEqual(try y("d1", in: pins), min(max(8, 500 - at), 980 - at), accuracy: 0.51)
                if tick == 10 { set(pins, "held", .list([])) }
            }
            XCTAssertGreaterThan(positions.count, 1)
            list.stopScroll(in: "")
            let offset = try XCTUnwrap(list.pageScroll).scrollOffset.y
            _ = list.display.advance(to: start + 1)
            list.notePinnedRowsRendered()
            XCTAssertEqual(list.pageScroll?.scrollOffset.y, offset)
            XCTAssertEqual(try y("d1", in: pins), min(max(8, 500 - offset), 980 - offset), accuracy: 0.51)
        }
    }

    func testAHeaderMayChangeTheRowsWhileItHearsThatItFloats() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-reentrant-held").replacingOccurrences(of: "Rect()", with: "Rect().fill(.accent)"))
        var heard: [String] = []
        pins.onEmit = { name, arguments in
            guard name == "held", let id = arguments.first?.asString else { return }
            heard.append(id)
            list.set("rows", .list((0 ..< 41 + heard.count).map { .int($0) }))
            list.updateNow()
        }
        self.scroll(list, scroll, to: 200)
        self.scroll(list, scroll, to: 700)
        XCTAssertEqual(heard, ["d0", "d0", "d1"])
        XCTAssertEqual(try y("d1", in: pins), 8)
    }

    func testAnEmitCanDisconnectTheSourceDuringPlacement() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-reentrant-held").replacingOccurrences(of: "Rect()", with: "Rect().fill(.accent)"))
        self.scroll(list, scroll, to: 450)
        let layer = try XCTUnwrap(pins.attachmentLayer(id: "d1"))
        pins.onEmit = { [weak pins] name, _ in
            if name == "held" { pins?.pinRows(to: nil) }
        }
        self.scroll(list, scroll, to: 700)
        XCTAssertNil(pins.pins?.source)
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
        XCTAssertTrue(contains([1, 0, 0, 1], in: pins.content))
        pins.runtime.set("green", .bool(true))
        self.scroll(list, scroll, to: 150)
        XCTAssertTrue(contains([0, 1, 0, 1], in: pins.content))
        XCTAssertEqual(try y("pin", in: pins), 8)
    }

    func testAPinUsesTheScrollOfTheFittingAlternative() throws {
        let source = try Self.fixture("scroll-target-width").replacingOccurrences(of: "Rect().frame(height: 900)", with: """
        List(spacing: 0) { for row in range(40) key row { Rect().frame(height: 50).fillWidth() }.rowHeight(50) }
        """)
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"), source: source, width: 400)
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
        let layer = try XCTUnwrap(pins.attachmentLayer(id: "topic"))
        let key = try XCTUnwrap(layer.animationKeys()?.first { $0.hasPrefix("loom.rowPin.move") })
        let track = try XCTUnwrap(layer.animation(forKey: key) as? CAKeyframeAnimation)
        XCTAssertEqual(track.values?.compactMap { ($0 as? NSValue)?.pointValue.y }, [-32, 0])
        XCTAssertEqual(track.duration, 0.2)
    }

    func testAReleaseBeforeListLayoutKeepsItsNativeTransition() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-held-headers"))
        self.scroll(list, scroll, to: 300)
        let plugin = try XCTUnwrap(pins.pins)
        let held = CACurrentMediaTime()
        XCTAssertEqual(try y("d1", in: pins), 200)
        pins.holdRowPins()
        var rows = Array(0..<40)
        rows.swapAt(10, 11)
        list.runtime.set("rows", .list(rows.map(Value.int)))
        pins.releaseRowPins(duration: 0.2, timing: CAMediaTimingFunction(name: .linear))
        XCTAssertTrue(plugin.changes.pendingRelease)
        XCTAssertNotNil(plugin.transition)
        let before = CACurrentMediaTime()
        list.updateNow()
        let after = CACurrentMediaTime()
        XCTAssertFalse(plugin.changes.pendingRelease)
        XCTAssertNil(plugin.transition)
        XCTAssertEqual(try y("d1", in: pins), 250)
        let layer = try XCTUnwrap(pins.attachmentLayer(id: "d1"))
        let key = try XCTUnwrap(layer.animationKeys()?.first { $0.hasPrefix("loom.rowPin.move") })
        let track = try XCTUnwrap(layer.animation(forKey: key) as? CAKeyframeAnimation)
        XCTAssertEqual(track.values?.compactMap { ($0 as? NSValue)?.pointValue.y }, [-50, 0])
        XCTAssertEqual(track.duration, 0.2)
        let start = layer.convertTime(track.beginTime, to: nil)
        XCTAssertGreaterThanOrEqual(start, held - 0.001)
        XCTAssertLessThanOrEqual(start + before - held, after + 0.001)
        let middle = LoomLayerPresentation.geometry(of: layer, at: start + 0.1)
        XCTAssertEqual(250 + middle.position.y - layer.position.y, 225, accuracy: 0.01)
        XCTAssertEqual(LoomLayerPresentation.geometry(of: layer, at: start + 0.201).position.y, layer.position.y, accuracy: 0.01)
    }

    func testAViewSlidesWhenItPassesFromOneLeaderToTheNext() throws {
        let (list, pins, scroll) = try pair(Self.fixture("row-pin-leader-switch"))
        self.scroll(list, scroll, to: 440)
        XCTAssertEqual(try y("topic", in: pins), 28)
        let layer = try XCTUnwrap(pins.attachmentLayer(id: "topic"))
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

}

final class HostedScrollUpdateTests: LoomUITestCase {
    private func openSections(_ name: String = "section-scroll") throws -> LoomMacPageView {
        let view = try shown(openPage(Self.fixture(name), width: 300, height: 400, trust: .app, encoded: true))
        view.frameClock.drive(period: 1.0 / 60, from: CACurrentMediaTime())
        view.onEmit = { [weak view] _, values in
            DispatchQueue.main.async { view?.runtime.set("told", values[0]) }
        }
        return view
    }

    private func checkUpdates(_ view: LoomMacPageView, waitForOffset: Bool = false, changes: () -> Void) {
        var updates = 0
        view.onUpdate = { _ in
            updates += 1
            if updates == 50 { view.frameClock.advanceManual(to: view.frameClock.frameTarget + 2) }
        }
        defer { view.onUpdate = nil }
        changes()
        for _ in 0..<6 { awaitMain() }
        if waitForOffset {
            for _ in 6..<200 {
                if view.runtime.value(of: "offset")?.asDouble == view.scrollView("feed").map({ Double($0.scrollOffset.y) }) { break }
                awaitMain(after: 0.01)
            }
        }
        XCTAssertLessThan(updates, 10)
    }

    func testOffsetHandlersDuringJumps() throws {
        for variable in [false, true] {
            let view = try openSections(variable ? "section-scroll-variable" : "section-scroll")
            let targets = variable ? [1736, 4122, 9584, 6200] : [8000, 900, 5200]
            var corrected = 0
            for (i, target) in targets.enumerated() {
                let start = CACurrentMediaTime()
                view.frameClock.advanceManual(to: start)
                if variable {
                    checkUpdates(view, waitForOffset: true) {
                        view.jumpRows(in: "feed", to: CGFloat(target), duration: i.isMultiple(of: 2) ? 1 : 0)
                        view.updateNow()
                        view.frameClock.advanceManual(to: start + 2)
                    }
                    let y = try XCTUnwrap(view.scrollView("feed")).scrollOffset.y
                    if y != CGFloat(target) { corrected += 1 }
                    XCTAssertEqual(view.runtime.value(of: "offset")?.asDouble ?? .nan, y, accuracy: 0.01)
                    XCTAssertEqual(view.element(id: "label")?.style.text, "section \(Int(y / 100))")
                } else {
                    view.jumpRows(in: "feed", to: CGFloat(target), duration: 1)
                    view.frameClock.advanceManual(to: start + 0.1)
                    checkUpdates(view) { view.runtime.set("tick", .int(i + 1)) }
                    let motion = try XCTUnwrap(view.shownScroll(in: "feed"))
                    XCTAssertTrue(motion.jumps)
                    XCTAssertEqual(motion.rest, CGFloat(target), accuracy: 0.5)
                    let section = target / 1000
                    XCTAssertEqual(view.element(id: "label")?.style.text, "tick \(i + 1) section \(section) told \(section)")
                }
            }
            if variable {
                XCTAssertGreaterThan(corrected, 0)
            } else {
                XCTAssertEqual(view.runtime.value(of: "seen"), .list([.int(8), .int(0), .int(5)]))
            }
        }
    }

    func testSeedSevenJumpsMatchInstantPixels() throws {
        let animated = try openSections()
        let instant = try openSections()
        let jumps: [(CGFloat, [Double])] = [
            (6997, [0.4995172149039466, 0.6340450523218178]),
            (5626, [0.4987871902637294, 0.5600551473138059, 0.8924176484928733]),
            (11789, [0.25281005189736694, 0.8279901742028776, 0.8962701894510289]),
            (14009, [0.022230356822914632]),
            (8286, [0.9898983404639199]),
            (9291, [0.4456887246144564, 0.5488531538303223, 0.7568288748562402]),
            (13296, [0.13211192566181673]),
            (2872, [0.3395487776462516]),
            (15600, [0.0333624895236756, 0.638056302189994]),
            (10692, [0.5218492981650388]),
            (14752, [0.039206837602321576, 0.27997504356188874]),
            (4369, [0.2660121859137845, 0.2917257261914873, 0.3110013894950444]),
            (7964, [0.5930460878253414, 0.6501433229138645]),
            (8544, [0.36208945016411165, 0.8108466065599716]),
            (15590, [0.5200732062959532, 0.6565628570231579]),
            (1742, [0.1513199990963323, 0.9186180696587316]),
            (4471, [0.5388786478079864]),
            (3097, [0.20552371671689995, 0.8805446293203282]),
            (9922, [0.5465911779867699]),
            (3375, [0.6121571327848251]),
        ]
        for (i, jump) in jumps.enumerated() {
            let (target, moments) = jump
            let start = CACurrentMediaTime() + Double(i * 10)
            animated.frameClock.advanceManual(to: start)
            animated.jumpRows(in: "feed", to: target, duration: 1)
            for (change, moment) in moments.enumerated() {
                animated.frameClock.advanceManual(to: start + moment)
                checkUpdates(animated) { animated.runtime.set("tick", .int(i * 10 + change)) }
            }
            animated.frameClock.advanceManual(to: start + 2)
            XCTAssertEqual(animated.shownScroll(in: "feed")?.jumps, false)
            instant.scrollRows(in: "feed", to: target, animated: false)
            instant.runtime.set("tick", .int(i * 10 + moments.count - 1))
            for _ in 0..<6 { awaitMain() }
            for slot in animated.runtime.document.state {
                XCTAssertEqual(animated.runtime.value(of: slot.name), instant.runtime.value(of: slot.name), "jump \(i), \(slot.name)")
            }
        }
        func image(_ view: LoomMacPageView) throws -> Data {
            try XCTUnwrap(view.window.flatMap { LoomHeadless.image(of: $0) }?.dataProvider?.data as Data?)
        }
        let moved = try image(animated)
        let jumped = try image(instant)
        XCTAssertEqual(moved.count, jumped.count)
        XCTAssertLessThanOrEqual(zip(moved, jumped).lazy.map { abs(Int($0) - Int($1)) }.max() ?? 0, 16)
    }
}

final class HostedHeaderTests: LoomUITestCase {
    func testUnpinnedLayersReturnToTheirRows() throws {
        let view = try openPage(Self.fixture("unpinned-header"), width: 400, height: 600, encoded: true)
        keepWindow(view, style: [.titled])
        let items: [Value] = (0..<200).map { .record(["id": .int($0), "s": .bool($0 % 10 == 0)]) }
        set(view, "items", .list(items))
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, by: 100)
        view.scroll(scroll, by: 400)
        CATransaction.flush()
        let root = try XCTUnwrap(view.layer)
        var checked = 0
        for i in 0..<200 where i != 10 {
            let id = "r\(i)"
            guard let layer = view.attachmentLayer(id: id), layer.superlayer != nil else { continue }
            let row = try XCTUnwrap(view.pageRect(id: id))
            XCTAssertEqual(layer.convert(layer.bounds, to: root).minY, row.minY, accuracy: 0.5, id)
            XCTAssertEqual(layer.zPosition, 0, id)
            checked += 1
        }
        XCTAssertGreaterThan(checked, 0)
    }
}
