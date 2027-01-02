import AppKit
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI
import XCTest
import LoomCoreAnimationCA

#if DEBUG
extension PageDrawingTests {
    func testBlurCapturesEachPictureOnce() throws {
        let kept = LoomShaderState.keepsCaptures
        LoomShaderState.keepsCaptures = true
        defer { LoomShaderState.keepsCaptures = kept }
        let images = FakeImageSource()
        let view = try self.shown(openPage(Self.fixture("rust-blur-pictures"), width: 100, height: 120, images: images, trust: .app))
        let shaders = pieces(view.renderer.root).compactMap { ($0 as? LoomLayer)?.shader }
        XCTAssertEqual(shaders.map(\.captures), [1, 1, 1])
        XCTAssertTrue(shaders.allSatisfy { $0.lastCapture.flatMap { NSBitmapImageRep(cgImage: $0).colorAt(x: 4, y: 4) }?.alphaComponent == 1 })
        func deliver(_ name: String, _ image: CGImage?, _ counts: [Int]) {
            images.loads.filter { $0.name == name }.forEach { $0.update(image, false) }
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.1))
            XCTAssertEqual(shaders.map(\.captures), counts)
        }
        deliver("peer:1", FakeImageSource.image("first"), [2, 1, 1])
        deliver("peer:1", FakeImageSource.image("first"), [2, 1, 1])
        deliver("peer:1", FakeImageSource.image("second"), [3, 1, 1])
        deliver("peer:2", FakeImageSource.image("mask"), [3, 2, 2])
        deliver("peer:1", nil, [4, 2, 2])
    }

    func testScrollingKeepsTheContentsOfBlurredBadges() throws {
        let view = try self.shown(openPage(Self.fixture("rust-redraw"), width: 120, height: 180, images: FakeImageSource(), trust: .app))
        let root = view.renderer.root, scroll = try XCTUnwrap(view.firstScroll())
        func step(_ y: CGFloat, wait: TimeInterval = 0.016) {
            let dy = scroll.scrollPosition - y
            view.pointer(3, at: CGPoint(x: 12, y: 12), window: .zero, flags: 0, [
                .double(0), .double(dy), .int(wait > 0.1 ? 1 : 2), .int(0), .bool(true), .int(0),
                .bool(false), .double(0), .double(dy), .int(1), .double(CACurrentMediaTime())
            ])
            view.updateNow()
            XCTAssertEqual(view.pageRect(id: "badge1", skipHidden: false, layoutOnly: true)?.minY, 60 - y)
            LoomShaders.refresh()
            RunLoop.main.run(until: Date().addingTimeInterval(wait))
        }
        step(12, wait: 0.2)
        let redraws = RedrawCounter(root), draws = LoomShaders.drawCount
        for i in 1...60 { step(12 + CGFloat(min(i, 60 - i)) / 2); redraws.sample(root) }
        XCTAssertEqual(redraws.count, 0); XCTAssertEqual(LoomShaders.drawCount, draws)
        view.set("tint", .string("#d08020"))
        view.updateNow()
        step(12, wait: 0.2)
        let recolored = LoomShaders.drawCount
        XCTAssertGreaterThan(recolored, draws)
        view.set("shift", .int(6))
        view.updateNow()
        step(12, wait: 0.2)
        XCTAssertGreaterThan(LoomShaders.drawCount, recolored)
    }

    func testPagesOutOfSightWaitForTheScrollAndCatchUpWhenShown() throws {
        let source = "state rows = 1\nScrollView { List(spacing: 0) { for i in range(rows) key i { Rect().frame(height: 40) }.rowHeight(40) } }"
        let chat = try shown(openPage(source, width: 200, height: 120, state: ["rows": .int(100)], trust: .app))
        let hidden = try shown(openPage(source, width: 200, height: 120, trust: .app))
        let detached = openPage(document: try LoomCompiler.compile(source), frame: CGRect(x: 0, y: 0, width: 200, height: 120))
        hidden.isHidden = true; detached.updateNow()
        XCTAssertNotNil(chat.firstScroll())
        chat.window?.orderFrontRegardless()
        hidden.window?.orderFrontRegardless()
        func turn(_ seconds: Double) { RunLoop.main.run(until: Date(timeIntervalSinceNow: seconds)) }
        func waiting(_ view: LoomMacPageView) -> Bool { view.hasPendingUpdate }
        chat.scrollWheel(with: wheel(dy: -40, phase: 1), at: CGPoint(x: 80, y: 60))
        for view in [chat, hidden, detached] { view.set("rows", .int(200)) }
        turn(0.02)
        XCTAssertFalse(waiting(chat)); XCTAssertTrue(waiting(hidden)); XCTAssertTrue(waiting(detached))
        hidden.isHidden = false
        XCTAssertFalse(waiting(hidden)); XCTAssertTrue(waiting(detached)); XCTAssertEqual(hidden.value(of: "rows"), .int(200))
        turn(0.4)
        XCTAssertFalse(waiting(detached))
        hidden.isHidden = true; hidden.set("rows", .int(300)); turn(0.02)
        XCTAssertFalse(waiting(hidden))
    }

    func testConditionalMediaOnlyNeedsAHostWhenItsRustRowAppears() throws {
        let source = "state ready = false\nstate shown = false\nstate dimmed = true\nScrollView { List(spacing: 0) { for i in range(200) key i { ZStack { if shown && i == 5 { Media(ready ? \"test\" : \"next\").frame(width: 70, height: 30).opacity(ready ? 1 : 0.5).id(\"slot\") } }.opacity(ready || !dimmed ? 1 : 0.5).frame(height: 40).fillWidth() }.rowHeight(40) } }"
        var available = true, ready: Value?
        let view = try hostedPage(source, configure: { $0.setFrameSize(CGSize(width: 200, height: 120)) }) { _, _ in available ? EmptyControl(layerBacked: true, followsOpacity: true) : nil }
        view.onUpdate = { [weak view] _ in ready = view?.value(of: "ready") }
        view.set("ready", .bool(true)); view.updateNow()
        XCTAssertEqual(ready, .bool(true))
        let scroll = try XCTUnwrap(view.firstScroll()); view.scroll(scroll, toOffset: 200)
        XCTAssertTrue(view.session.lazyForEaches.isEmpty)
        view.set("shown", .bool(true))
        view.updateNow()
        XCTAssertEqual(natives(view).first?.frame.size, CGSize(width: 70, height: 30)); XCTAssertTrue(view.session.lazyForEaches.isEmpty)
        let control = try XCTUnwrap(view.slots.elements.first?.renderObject as? LoomNativeControl)
        view.publish("ready", .bool(false)); view.updateNow()
        XCTAssertTrue((view.slots.elements.first?.renderObject as? LoomNativeControl) === control); XCTAssertEqual(view.slots.elements.first?.style.image, "next")
        XCTAssertTrue(view.nativeView(id: "slot") === control.view)
        XCTAssertEqual(control.view.layer?.opacity, 0.25)
        view.set("dimmed", .bool(false))
        view.updateNow()
        XCTAssertTrue((view.slots.elements.first?.renderObject as? LoomNativeControl) === control)
        XCTAssertEqual(control.view.layer?.opacity, 0.5)
        view.scroll(scroll, toOffset: 180)
        XCTAssertEqual(natives(view).first?.frame.minY, 25); XCTAssertTrue(view.session.lazyForEaches.isEmpty)
        view.set("shown", .bool(false))
        view.updateNow(); XCTAssertTrue(natives(view).isEmpty); XCTAssertNil(view.nativeView(id: "slot"))
        available = false; view.set("shown", .bool(true))
        view.updateNow(); XCTAssertTrue(natives(view).isEmpty)
        available = true; view.resourcesChanged()
        view.updateNow()
        XCTAssertEqual(natives(view).first?.frame.minY, 25)
    }

    func testPinnedLivePhotosAndTheEditorKeepTheirPageInRust() throws {
        let actual = try ["live:0", "live:10", "live:30", "composer:field"].reduce(into: [String: LoomViewSlot]()) {
            $0[$1] = LoomViewSlot(openPage(document: try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false))
        }
        let list = try shown(openPage("ScrollView { List(spacing: 0) { for i in range(200) key i { Rect().frame(height: 30 + i % 3) }.rowHeight(30 + i % 3) } }", width: 200, height: 160, trust: .app))
        let page = try hostedPage(Self.fixture("media-slot-pinned"), configure: { $0.setFrameSize(list.frame.size) }) { e, _ in actual[e.image] }
        page.pinRows(to: list)

        let pinned: [[String: CGRect]] = try swiftDrawing("pinned")
        XCTAssertEqual(pinned.count, 60)
        for step in 0..<60 {
            let lift = step / 20 * 7
            if step % 20 == 0 { page.publish("lift", .int(lift)); page.updateNow() }
            list.scroll(try XCTUnwrap(list.firstScroll()), toOffset: CGFloat(step * 31))
            page.updateNow()
            XCTAssertEqual(actual.mapValues { $0.view.frame }, pinned[step], "at \(step * 31)")
            XCTAssertEqual(actual["composer:field"]?.view.frame.minY, CGFloat(120 - lift))
        }
        XCTAssertGreaterThan(Set(actual.values.map(\.view.frame.minY)).count, 2)
        XCTAssertEqual(page.text.layouts, 0)
    }

    func testSlotsInScrollsAndClipsStayWithRust() throws {
        let frames: [[CGRect]] = try swiftDrawing("clip-frames"), hitsByStep: [[String?]] = try swiftDrawing("clip-hits")
        let shown = try picturesFromSwift("clip")
        let slots = try ["card", "plain", "fixed", "over"].map { ($0, LoomViewSlot(openPage(document: try LoomCompiler.compile("Rect().fill(\"#ff0000\").fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false))) }
        let view = try hostedPage(Self.fixture("media-slot-clipped"), configure: { $0.setFrameSize(CGSize(width: 200, height: 160)) }) { e, _ in slots.first { $0.0 == e.image }?.1 }
        let window = try XCTUnwrap(view.window)
        for (step, offset) in [0, 15, 60, 118, 7].enumerated() {
            view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: CGFloat(offset), animated: false)
            let hits = [CGPoint(x: 23, y: 62), CGPoint(x: 60, y: 90), CGPoint(x: 60, y: 10), CGPoint(x: 130, y: 90), CGPoint(x: 12, y: 153), CGPoint(x: 188, y: 8), CGPoint(x: 20, y: 143), CGPoint(x: 40, y: 143)].map { point in
                let hit = window.contentView?.superview?.hitTest(view.convert(point, to: nil)); return slots.first { $0.1.view === hit }?.0
            }
            let now = (slots.map { view.convert($0.1.view.bounds, from: $0.1.view) }, hits, try picture(view))
            XCTAssertEqual(view.text.layouts, 0)
            XCTAssertEqual(now.0[2], CGRect(x: 180, y: 2, width: 18, height: 18))
            XCTAssertEqual(now.0, frames[step], "\(offset)"); XCTAssertEqual(now.1, hitsByStep[step], "\(offset)")
            XCTAssertLessThan(try differing(now.2, shown[step]), 12, "\(offset)")
        }
    }

    func testTokensAndASearchFieldAreEditedOnTheRustPage() throws {
        let view = try self.shown(openPage(Self.fixture("token-field"), width: 260, height: 160, trust: .app))
        view.window?.orderFrontRegardless()
        var seen: [Value?] = [], shown = [try picture(view)]
        func note() throws { view.updateNow(); RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.6)); view.updateNow(); seen += ["q", "removed", "count"].map { view.value(of: $0) }; shown.append(try picture(view)) }
        let field = try XCTUnwrap(view.element(id: "tokens"))
        let way: [Value] = [.int(Int(view.tree.node)), .int(0), .null, .int(Int(field.node)), .int(0), .null]
        var token = view.session.handle?.observe([.string("tokenRect"), .list(way), .int(2)])
        let bob = try XCTUnwrap(token?.rect()).offsetBy(dx: field.frame.minX, dy: field.frame.minY)
        let cross = CGPoint(x: bob.maxX - 12, y: bob.midY)
        try click(view, cross)
        try note()
        view.insertText("ab", replacementRange: view.selectedRange())
        try note()
        view.publish("more", .bool(true)); try note()
        XCTAssertEqual(view.text.layouts, 0)
        seen += try ["tokens", "find"].map { .double(view.rect(of: try XCTUnwrap(view.element(id: $0))).width) }; XCTAssertEqual(seen.suffix(2), [.double(244), .double(244)]); try note()
        XCTAssertEqual(seen.map { String(describing: $0) }, try swiftDrawing(nextSample()))
        XCTAssertEqual(seen.prefix(4), [.string(""), .int(2), .int(1), .string("ab")])
        let expected = try picturesFromSwift(drawingName)
        XCTAssertEqual(expected.count, shown.count)
        for (index, pair) in zip(expected, shown).enumerated() { XCTAssertLessThan(try differing(pair.0, pair.1), 12, "\(index)") }
    }

    func testAFieldIsMadeOnceAndFoundUnderThePointerAfterOpening() throws {
        let view = try self.shown(openPage(Self.fixture("token-field"), width: 400, height: 200, trust: .app))
        view.updateNow()
        let fields = view.elements(where: { $0.style.id == "tokens" })
        XCTAssertEqual(fields.count, 1)
        let field = try XCTUnwrap(view.element(id: "tokens"))
        let way: [Value] = [.int(Int(view.tree.node)), .int(0), .null, .int(Int(field.node)), .int(0), .null]
        var token = view.session.handle?.observe([.string("tokenRect"), .list(way), .int(1)])
        let chip = try XCTUnwrap(token?.rect()).offsetBy(dx: field.frame.minX, dy: field.frame.minY)
        XCTAssertTrue(try XCTUnwrap(fields.first).frame.contains(CGPoint(x: chip.midX, y: chip.midY)))
        XCTAssertTrue(view.textInputResponder(id: "tokens") === view)
    }

    func testSlotsUnderAPathADisabledPanelAndEachOtherLookAsInSwift() throws {
        let pictures = try ["ZStack { Media(\"#ff0000\").frame(width: 80, height: 80) }.clip().mask(path: \"M40 0L80 80L0 80Z\")",
                             "ZStack { Media(\"#ff0000\").frame(width: 80, height: 60) }.disabled(true)",
                             "ZStack { for c in [\"#ff0000\", \"#00ff00\", \"#0000ff\", \"#ffff00\"] { Media(c).frame(width: c == \"#ff0000\" ? 80 : c == \"#00ff00\" ? 60 : c == \"#0000ff\" ? 40 : 20, height: 60) } }"].map { source in
            let view = try hostedPage(source, configure: { $0.setFrameSize(CGSize(width: 100, height: 100)) }) { e, _ in
                guard let child = try? openPage("Rect().fill(\"\(e.image)\").fillWidth().fillHeight()", width: 0, height: 0, trust: .app) else { return nil }
                return LoomViewSlot(child)
            }
            for _ in 0 ..< 2 { view.updateNow() }
            return try picture(view)
        }
        let expected = try picturesFromSwift(drawingName)
        XCTAssertEqual(expected.count, pictures.count)
        for (index, pair) in zip(expected, pictures).enumerated() { XCTAssertLessThan(try differing(pair.0, pair.1), 12, "\(index)"); XCTAssertGreaterThan(try differing(pair.0, pictures[(index + 1) % 3]), 100) }
    }

    func testAViewOfTheAppTakesItsOwnOpacityOnceAsInSwift() throws {
        final class Icon: EmptyControl { override func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) { view.alphaValue = element.opacity } }
        let source = "state volume = 1.0\nZStack { ZStack { Media(\"on\").opacity(volume > 0 ? 1 : 0)\nMedia(\"off\").opacity(volume > 0 ? 0 : 1) }.opacity(0.5) }.frame(width: 60, height: 60)"
        for follows in [false, true] {
            let icons = ["on", "off"].map { ($0, Icon(layerBacked: true, followsOpacity: follows)) }
            let view = try hostedPage(source, configure: { $0.setFrameSize(CGSize(width: 60, height: 60)) }) { e, _ in icons.first { $0.0 == e.image }?.1 }
            for volume in [1.0, 0, 1] {
                view.publish("volume", .double(volume)); view.updateNow()
                XCTAssertEqual(icons.map { $0.1.view.layer?.opacity }, [volume, 1 - volume].map { Float($0 * (follows ? 0.5 : 1)) }, "true true \(follows) \(volume)")
            }
        }
    }

    func testSlotsInAPagerMoveWithItsPages() throws {
        let slots = try ["one", "two"].map { ($0, LoomViewSlot(openPage(document: try LoomCompiler.compile("Rect().fill(\"#ff0000\").fillWidth().fillHeight()"), frame: .zero, trust: .app))) }
        let source = "state page = 0\nZStack { Pager(selection: $page) { for tab in [\"one\", \"two\"] key tab { Media(tab).fillWidth().fillHeight().id(\"page.\" + tab) } }.fillWidth().fillHeight()\nMedia(\"\").frame(width: 10, height: 10) }.fillWidth().fillHeight()"
        let view = try hostedPage(source, configure: { $0.setFrameSize(CGSize(width: 200, height: 120)) }) { e, _ in slots.first { $0.0 == e.image }?.1 }
        func place(_ slot: Int) -> CGRect? { let shown = slots[slot].1.view; return shown.window == nil ? nil : view.convert(shown.bounds, from: shown) }
        for page in [0, 1, 0] {
            view.publish("page", .int(page)); view.updateNow()
            let start = Date().timeIntervalSince1970
            var way: [CGFloat] = []
            for frame in 1...60 where way.last != 0 {
                _ = view.display.advance(to: start + Double(frame) * 0.02)
                view.updateNow()
                way.append(place(page)?.minX ?? .infinity)
            }
            XCTAssertEqual(place(page), CGRect(x: 0, y: 0, width: 200, height: 120)); XCTAssertNotEqual(place(1 - page)?.minX, 0)
            if way.count > 1 { XCTAssertTrue(way.contains { abs($0) > 0 && abs($0) < 200 }) }
        }
        XCTAssertEqual(view.text.layouts, 0)
    }

    func testAPluginThatOnlyListensLeavesTheListWithRustUntilItTakesAPress() throws {
        var renders = 0, scrolls = 0, moves = 0, holds = false
        let view = try self.shown(openPage(#"state count = 200\#nScrollView { List(spacing: 0) { for i in range(count) key i { Rect().frame(height: 40).id("row\(i)") }.rowHeight(40) } }"#, width: 200, height: 160, trust: .app))
        view.onUpdate = { _ in renders += 1 }
        let stop = view.followScrolls { scrolls += 1 }
        defer { stop() }
        view.onHostPointerMove = { if $0 != nil { moves += 1 } }
        view.onHostPrimaryPointer = { _, _ in holds }
        view.publish("count", .int(300)); view.updateNow()
        XCTAssertEqual(renders, 1)
        view.scroll(try XCTUnwrap(view.firstScroll()), toOffset: 900)
        XCTAssertEqual(scrolls, 1)
        XCTAssertEqual(view.text.layouts, 0); XCTAssertTrue(view.session.lazyForEaches.isEmpty)
        let frame = try XCTUnwrap(view.pageRect(id: "row23", skipHidden: false, layoutOnly: true))
        send(.mouseMoved, to: view, CGPoint(x: frame.midX, y: frame.midY), at: CACurrentMediaTime())
        XCTAssertEqual(moves, 1); XCTAssertEqual(view.text.layouts, 0); XCTAssertTrue(view.session.lazyForEaches.isEmpty)
        try click(view, CGPoint(x: frame.midX, y: frame.midY))
        XCTAssertEqual(view.text.layouts, 0); XCTAssertTrue(view.session.lazyForEaches.isEmpty)
        holds = true
        view.publish("count", .int(400)); view.updateNow()
        XCTAssertNotNil(view.session.handle)
        XCTAssertEqual(renders, 2)
    }

    func testLivePageOwnsLazyRowResourceLifetimes() throws {
        let functions = LoomLibraries([LoomLibrary(name: "app", summary: "", functions: [LoomFunction("app.rowData", ["k"], kind: .pure, access: .app, summary: "")])])
        var active: [Value: LoomLazyRowLifetime] = [:], prepared = Set<LoomLazyRowLifetime>(), retired = Set<LoomLazyRowLifetime>()
        functions.implement("app.rowData") { args in
            XCTAssertNotNil(active[args[0]])
            return .string(args[0].text)
        }
        let source = "import app\nstate rows = []\nScrollView { List(spacing: 0) { for r in rows key r { Text(app.rowData(r)).frame(height: 40) }.rowHeight(40) } }"
        let frame = CGRect(x: 0, y: 0, width: 200, height: 160)
        var context = LoomUIContext(theme: .light, localize: { $0 }); context.libraries = functions
        let view = openPage(document: try LoomCompiler.compile(source, libraries: functions), context: context, initialState: ["rows": .list((0..<200).map(Value.int))], frame: frame, trust: .app, rendersInitially: false)
        XCTAssertTrue(view.bindRowResources(prepare: { life, item in
            XCTAssertEqual(life.key, item); XCTAssertTrue(prepared.insert(life).inserted); active[item] = life
        }, retire: { life in
            XCTAssertTrue(retired.insert(life).inserted); if active[life.key] === life { active[life.key] = nil }
        }))
        let window = keepWindow(view); window.orderFrontRegardless()
        view.updateNow()
        XCTAssertNotNil(active[.int(0)])
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, toOffset: 4000, animated: false)
        XCTAssertNotNil(active[.int(100)]); XCTAssertNil(active[.int(0)]); XCTAssertTrue(view.session.lazyForEaches.isEmpty)
        XCTAssertFalse(retired.isEmpty); XCTAssertLessThan(active.count, 40)
    }

    func testRaisedRustPlanePlacesTheDropShieldFromItsLiveFrame() throws {
        let source = "state visible = true\nstate payload = []\nZStack(alignment: .topLeading) { Rect().fillWidth().fillHeight().belowNatives()\n if visible { Rect().frame(width: 85, height: 40).margin(leading: 12, top: 20).aboveNatives().dropKinds(\"files\").onDrop { payload = files }.id(\"zone\") } }"
        let view = try self.shown(openPage(source, width: 200, height: 120, trust: .app))
        let zone = try XCTUnwrap(view.pageRect(id: "zone"))
        XCTAssertEqual(view.element(id: "zone")?.frame, zone)
        XCTAssertTrue(view.registeredDraggedTypes.contains(.fileURL))
        view.publish("visible", .bool(false)); view.updateNow()
        XCTAssertNil(view.pageRect(id: "zone"))
        view.setFrameSize(CGSize(width: view.bounds.width + 40, height: view.bounds.height + 20)); view.updateNow()
        XCTAssertEqual(view.display.upperRoot.frame.size, view.bounds.size)
    }

    func testLazyPointerRoutesHoverAndPressToTheVisibleRustRow() throws {
        let source = try Self.fixture("rust-page-pointer-rows")
        for document in [source, "meta hitTestDepthContainer = \"rowStack\"\n\(source).id(\"rowStack\")"] {
            let hover = try XCTUnwrap(picturesFromSwift("hover-\(document == source)").first)
            let page = try shown(openPage(document, width: 300, height: 240, trust: .app))
            page.scroll(try XCTUnwrap(page.firstScroll()), toOffset: 200)
            let frame = try XCTUnwrap(page.pageRect(id: "row5"))
            let point = CGPoint(x: frame.midX, y: frame.midY)
            XCTAssertTrue(page.hasControl(at: point))
            var cursorRow: Value?
            page.pointerCursor = { [weak page] point in XCTAssertEqual(page?.runtime.value(of: "over"), .int(-1)); cursorRow = page?.renderedRow(at: point)?.key; return nil }
            send(.mouseMoved, to: page, point, at: CACurrentMediaTime())
            XCTAssertEqual(cursorRow, .int(5))
            XCTAssertEqual(page.value(of: "over"), .int(5))
            XCTAssertEqual(try differing(hover, picture(page)), 0)
            var target = page.hitQuery("tap", point)
            let owner = try XCTUnwrap(target?.integer(8))
            send(.leftMouseDown, to: page, point, at: CACurrentMediaTime())
            XCTAssertEqual(page.value(of: "picked"), .int(5))
            var pressed = page.hitQuery("tap", point)
            XCTAssertEqual(pressed?.integer(8), owner)
            send(.leftMouseUp, to: page, point, at: CACurrentMediaTime())
            page.updateNow()
            XCTAssertEqual(page.value(of: "activations"), .int(1)); XCTAssertEqual(page.value(of: "phases"), .string("downup"))
            page.scroll(try XCTUnwrap(page.firstScroll()), toOffset: 240)
            var scrolled = page.hitQuery("tap", point)
            XCTAssertNotEqual(scrolled?.integer(8), owner)
            XCTAssertTrue(page.isLive && page.session.lazyForEaches.isEmpty)
        }
    }

    func testASwiftTreeBuiltAfterTheRustPageIsLaidOutWhole() throws {
        let child = openPage(document: try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false)
        let control = LoomViewSlot(child)
        let view = try hostedPage(Self.fixture("media-slot-late-size"), configure: { $0.setFrameSize(CGSize(width: 200, height: 100)) }) { e, _ in e.image == "history" ? control : nil }

        view.setFrameSize(CGSize(width: 220, height: 110)); view.updateNow()
        view.publish("size", .list([.int(180), .int(90)])); view.publish("member", .string("history")); view.updateNow()
        XCTAssertEqual(child.frame, CGRect(x: 0, y: 0, width: 180, height: 90))
        XCTAssertNotNil(view.readElements())
        XCTAssertEqual(child.frame, CGRect(x: 0, y: 0, width: 180, height: 90))
        XCTAssertEqual(view.elements(where: { $0.kind == .media }).first?.frame.size, CGSize(width: 180, height: 90))
    }

    func testTheHeightBesideAScrollIsCurrentInTheUpdateOfAnAttachedPage() throws {
        let view = try self.shown(openPage(Self.fixture("scroll-beside-growing-field"), width: 320, height: 300, trust: .app))
        view.updateNow()
        var heights: [CGFloat] = []
        view.onUpdate = { [unowned view] _ in heights.append(view.firstScroll().map { view.bounds.height - $0.frame.height } ?? 0) }
        view.set("field", .int(55))
        view.updateNow()
        XCTAssertEqual(Set(heights), [115])
        view.setFrameSize(CGSize(width: 320, height: 315))
        XCTAssertEqual(view.firstScroll().map { view.bounds.height - $0.frame.height }, 115)
        view.updateNow()
        XCTAssertEqual(Set(heights), [115])
    }

    func testAPageThatResizesItsHostWhileItUpdatesIsLaidOutAtTheNewSize() throws {
        let view = try self.shown(openPage(Self.fixture("scroll-beside-growing-field"), width: 320, height: 300, trust: .app))
        view.updateNow()
        view.onUpdate = { [unowned view] _ in
            guard let scroll = view.firstScroll() else { return }
            let height = view.bounds.height - scroll.frame.height + scroll.contentSize.height
            if view.frame.height != height { view.setFrameSize(CGSize(width: 320, height: height)) }
        }
        for field in [55, 72, 89, 40] {
            view.set("field", .int(field))
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
            XCTAssertEqual(view.frame.height, CGFloat(field) + 260)
            XCTAssertEqual(view.readElements()?.frame.size, view.bounds.size)
        }
    }

    func testAnAnimatedBoxKeepsItsNewSizeWhenThePageGrowsDuringTheAnimation() throws {
        let view = try shown(openPage(Self.fixture("animated-box-in-growing-page"), width: 320, height: 300, trust: .app))
        view.window?.orderFrontRegardless()
        view.updateNow()
        view.onUpdate = { [unowned view] _ in
            guard let scroll = view.firstScroll() else { return }
            let height = view.bounds.height - scroll.frame.height + scroll.contentSize.height
            if view.frame.height != height { view.setFrameSize(CGSize(width: 320, height: height)) }
        }
        for field in [57, 74, 91, 40] {
            view.set("field", .int(field))
            view.updateNow()
            _ = view.display.advance(to: Date().timeIntervalSince1970 + 0.5)
            for id in ["box", "inner"] {
                let layer = try XCTUnwrap(view.attachmentLayers(id: id).first), frame = layer.convert(layer.bounds, to: view.layer)
                XCTAssertEqual(layer.bounds.height, CGFloat(field), "\(id) \(field)")
                XCTAssertEqual(frame.maxY, view.bounds.height - 8, "\(id) \(field)")
            }
        }
    }

    func testMediaSizedBeforeJoiningTheWindowKeepsItsBounds() throws {
        for (fixture, rows) in [("media-slot-before-window", false), ("media-slot-beside-rows", false), ("media-slot-beside-rows", true)] {
            var mounts = 0
            let view = try hostedPage(Self.fixture(fixture), configure: { view in
                view.setFrameSize(CGSize(width: 360, height: 480))
                if rows { view.set("ready", .bool(true)) }
                view.updateNow()
            }, media: { _, _ in mounts += 1; return EmptyControl(layerBacked: true) })
            XCTAssertEqual(mounts, 1, fixture)

                XCTAssertEqual(view.slots.elements.count, 1, fixture)
            XCTAssertEqual(natives(view).count, 1, fixture)
            XCTAssertEqual(natives(view).first?.frame, view.bounds.insetBy(dx: 24, dy: 24), fixture)
        }
    }

    func testNamedMediaSlotsSurviveEveryTurnBetweenRustAndSwift() throws {
        let child = openPage(document: try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false)
        let aux = openPage(document: child.runtime.document, frame: .zero, trust: .app, rendersInitially: false)
        let control = LoomViewSlot(child), extra = LoomViewSlot(aux)
        let view = try hostedPage(Self.fixture("media-slot-placement"), configure: { $0.setFrameSize(CGSize(width: 200, height: 100)) }) { e, _ in e.image == "history" ? control : e.image == "aux" ? extra : nil }
        for width in [110, 120, 130, 140, 150] {
            view.publish("width", .int(width)); view.updateNow()
                XCTAssertEqual(child.frame, CGRect(x: 13, y: 11, width: CGFloat(width), height: 32))
            XCTAssertGreaterThan(try XCTUnwrap(view.subviews.firstIndex(of: child)), try XCTUnwrap(view.subviews.firstIndex(of: aux)))

            XCTAssertNotNil(view.readElements())
            XCTAssertEqual(view.element(id: "history")?.frame, child.frame)
            XCTAssertTrue(child.superview === view && aux.superview === view)
            XCTAssertEqual(child.frame, CGRect(x: 13, y: 11, width: CGFloat(width), height: 32))
            XCTAssertEqual(aux.frame, CGRect(x: 170, y: 50, width: 15, height: 12))
        }
    }

    func testATabGroupDrawnByRustKnowsItsAreaAndTakesThePress() throws {
        let view = try self.shown(openPage(Self.fixture("rust-tab-group"), width: 240, height: 60, trust: .app))
        let window = try XCTUnwrap(view.window)
        XCTAssertTrue(view.session.handle != nil)
        XCTAssertEqual(view.pageRect(id: "tabs"), CGRect(x: 20, y: 6, width: 200, height: 48))
        view.allowsHitTest = { [weak view] in view?.pageRect(id: "tabs")?.contains($0) == true }
        for (type, press) in [(NSEvent.EventType.leftMouseDown, view.mouseDown), (.leftMouseUp, view.mouseUp)] {
            let point = view.convert(NSPoint(x: 170, y: 30), to: nil)
            XCTAssertTrue(window.contentView?.superview?.hitTest(point) === view)
            press(try XCTUnwrap(NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)))
        }
        XCTAssertEqual(view.value(of: "picked"), .int(1))
    }

    func testAColumnInsertedAtAnyMomentStaysInTheWindow() throws {
        let steps: [(String, (LoomMacPageView) -> Void)] = [
            ("wake", { _ = $0.readElements() }), ("render", { $0.updateNow() }), ("sync", { $0.updateNow(); CATransaction.flush() }),
            ("resize", { $0.setFrameSize(CGSize(width: $0.frame.width + 10, height: $0.frame.height)) }),
            ("force", { $0.updateNow() }), ("display", { $0.window?.displayIfNeeded() }),
        ]
        for (first, before) in steps { for (second, after) in steps { for (third, last) in steps {
            let split = LoomSplit(frame: CGRect(x: 0, y: 0, width: 900, height: 500)), window = makeWindow(split.view)
            window.orderFrontRegardless()
            split.setRange(min: 300, max: 2000, state: .dual)
            let list = SplitTestPane(), chat = SplitTestPane(), folders = SplitTestPane()
            split.insert(pane: list, min: 300, max: 300)
            split.insert(pane: chat, min: 380, max: 2000)
            let host = try XCTUnwrap(split.view as? LoomMacPageView)
            split.layout()
            host.updateNow()
            before(host)
            split.insert(pane: folders, min: 90, max: 90, at: 0)
            split.setSidebarAccessory(pane: folders, trails: false, width: 90, collapsedWidth: 90)
            after(host)
            split.layout()
            last(host)
            host.updateNow()
            for pane in [folders, list, chat] { XCTAssertTrue(pane.splitPaneView.superview === split.view, "\(first) \(second) \(third) \(pane === folders ? "folders" : pane === list ? "list" : "chat")") }
            XCTAssertEqual(folders.splitPaneView.frame.width, 90, "\(first) \(second) \(third)")
            window.close()
        } } }
    }

    func testTheLivePagePlacesAndRetiresItsNamedMediaSlot() throws {
        let child = openPage(document: try LoomCompiler.compile("Rect().fill(.accent).fillWidth().fillHeight()"), frame: .zero, trust: .app, rendersInitially: false)
        let aux = openPage(document: child.runtime.document, frame: .zero, trust: .app, rendersInitially: false)
        for page in [child, aux] { page.setAccessibilityElement(true) }
        let view = try hostedPage(Self.fixture("media-slot-placement"), configure: { $0.setFrameSize(CGSize(width: 200, height: 100)) }) { e, _ in e.image == "history" ? LoomViewSlot(child) : e.image == "aux" ? LoomViewSlot(aux) : nil }
        XCTAssertTrue(child.superview === view && aux.superview === view)
        XCTAssertEqual(view.accessibilityChildren()?.compactMap { $0 as? LoomMacPageView }, [child, aux])
        XCTAssertEqual(aux.frame, CGRect(x: 170, y: 50, width: 15, height: 12))
        XCTAssertEqual(child.frame, CGRect(x: 13, y: 11, width: 90, height: 32))

        view.publish("width", .int(140)); view.updateNow()
        XCTAssertEqual(child.frame, CGRect(x: 13, y: 11, width: 140, height: 32))
        XCTAssertGreaterThan(try XCTUnwrap(view.subviews.firstIndex(of: child)), try XCTUnwrap(view.subviews.firstIndex(of: aux)))

        view.publish("member", .string("")); view.updateNow()
        XCTAssertNil(child.superview)
        XCTAssertEqual(view.accessibilityChildren()?.compactMap { $0 as? LoomMacPageView }, [])
        XCTAssertTrue(natives(view).isEmpty && aux.superview == nil)

        view.publish("member", .string("history")); view.updateNow()
        XCTAssertTrue(child.superview === view && aux.superview === view)
        view.childDocuments["detail"] = LoomChildDocument(document: child.runtime.document, trust: .app)
        view.publish("member", .string("detail")); view.updateNow()
        XCTAssertNil(child.superview)
        XCTAssertTrue(view.childView(id: "detail")?.isDescendant(of: view) == true && aux.superview === view)
    }

    func testRustOpeningBuildsOnlyItsPlatformScrollHandles() throws {
        let source = try Self.fixture("platform-scroll-eager")
        let view = try self.shown(openPage(source, width: 210, height: 120, trust: .app))
        let scroll = try XCTUnwrap(view.firstScroll())
        view.runtime.refreshEnvironment()
        XCTAssertNotNil(view.pageRect(id: "badge7", skipHidden: false, layoutOnly: true))
        XCTAssertTrue(view.session.lazyForEaches.isEmpty)
        XCTAssertTrue(view.element(id: "badge7")?.renderObject is LoomRowReference)
        view.scroll(scroll, toOffset: 300, animated: false)
        XCTAssertEqual(scroll.scrollOffset.y, 300)
        _ = view.readElements()
        XCTAssertTrue(view.firstScroll() === scroll)
        XCTAssertTrue(view.session.lazyForEaches.isEmpty)
        XCTAssertNotNil(view.element(id: "badge7"))
        XCTAssertEqual(scroll.scrollOffset.y, 300)
    }

    func testARoundVideoLayerIsCutRound() throws {
        let face = TestPlayer(key: "face")
        let source = #"ZStack { Media("face").frame(width: 36, height: 36).cornerRadius(18, curve: "continuous").clip().id("face") }"#
        let view = try self.shown(openPage(document: LoomCompiler.compile(source), frame: CGRect(origin: .zero, size: CGSize(width: 100, height: 100)), layers: { _ in face }, trust: .app, rendersInitially: false))

        XCTAssertTrue(view.isLive)
        let cut = sequence(first: face.layer, next: \.superlayer).prefix(4).first { $0.cornerRadius == 18 && $0.masksToBounds }
        XCTAssertEqual(cut?.bounds.size, CGSize(width: 36, height: 36))
    }

    func testScaledAncestorsDoNotReturnUnscaledControlBounds() throws {
        let source = #"VStack { Rect().frame(width: 60, height: 20).id("child") }.scale(0.5)"#
        let expected: CGRect = try swiftDrawing("scaled")
        let page = try shown(openPage(source, width: 300, height: 240, trust: .app))

        XCTAssertNil(page.pageRect(id: "child", skipHidden: false, layoutOnly: true))
        XCTAssertEqual(page.pageRect(id: "child"), expected)
    }

    func testTheHostHearsTheNewHeightOfAListThatRustLaidOut() throws {
        let view = try self.shown(openPage("state rows = []\nScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(height: 30) } } }.id(\"list\")", width: 200, height: 60, trust: .app))
        var heights: [CGFloat] = []; view.onUpdate = { [unowned view] _ in heights.append(view.firstScroll()?.contentSize.height ?? -1) }
        for count in [4, 9] { view.publish("rows", .list((0 ..< count).map(Value.int))); view.updateNow(); XCTAssertEqual(heights.last, CGFloat(count * 30)) }
        for (count, theme) in [(18, LoomTheme.light), (6, .dark)] {
            view.replaceTheme(theme)
            view.updateNow()
            view.publish("rows", .list((0 ..< count).map(Value.int))); view.updateNow()
            view.updateNow()
            XCTAssertEqual(heights.last, CGFloat(count * 30))
            XCTAssertTrue(view.element(id: "list") === view.firstScroll())
        }
    }

    func testAHostedViewFollowsAJumpOfItsPage() throws {
        let source = "ScrollView { VStack(spacing: 0) { Rect().frame(height: 100); Media(\"test\").frame(width: 70, height: 30); Rect().frame(height: 400); Rect().frame(height: 30).id(\"target\"); Rect().frame(height: 400) } }"
        let view = try hostedPage(source, configure: { $0.setFrameSize(CGSize(width: 200, height: 500)) }) { _, _ in EmptyControl() }
        let hosted = try XCTUnwrap(natives(view).first)
        XCTAssertEqual(hosted.frame.minY, 100); XCTAssertTrue(view.reveal(id: "target", animated: false, flash: false))
        let offset = try XCTUnwrap(view.firstScroll()).scrollOffset.y; XCTAssertGreaterThan(offset, 30); XCTAssertEqual(view.convert(hosted.bounds, from: hosted).minY, 100 - offset)
    }

    func testAHostedViewFadesWithEveryViewAroundIt() throws {
        let slot = { (name: String) in "Media(\"\(name)\").frame(width: 40, height: 40)" }
        let source = """
        state a = 1\nstate b = 1\nstate own = 1\non fade(to) { withAnimation(0.4) { a = to } }
        VStack(spacing: 0) { ZStack { ZStack { \(slot("one")).opacity(own) }.opacity(a) }.opacity(b); ScrollView { VStack(spacing: 0) { ZStack { \(slot("two")) }.opacity(a); \(slot("three")).opacity(own); Rect().frame(height: 300) } }.frame(height: 100).opacity(b); \(slot("own")); ZStack { \(slot("top")) }.opacity(a).aboveNatives() }
        """
        var made: [String: EmptyControl] = [:]
        let view = try hostedPage(source, configure: { $0.setFrameSize(CGSize(width: 100, height: 240)) }) { element, _ in let control = EmptyControl(layerBacked: true, followsOpacity: true); made[element.image] = control; return control }
        view.window?.orderFrontRegardless()
        XCTAssertNotNil(view.session.handle)
        func seen(_ layer: CALayer?) -> Float { sequence(first: layer, next: { $0?.superlayer }).prefix { $0 != nil && $0 !== view.layer }.reduce(1) { $0 * ($1?.presentation()?.opacity ?? $1?.opacity ?? 1) } }
        func look(_ step: String) -> String { view.updateNow(); CATransaction.flush(); return step + ["one", "two", "three", "own", "top"].map { String(format: " %.2f", seen(made[$0]?.view.layer)) }.joined() + (made["one"].map { view.hitTest(view.convert(CGPoint(x: 50, y: 20), to: view.superview)) === $0.view } == true ? " hit" : "") }
        made["own"]?.view.layer?.opacity = 0.7; var steps = [look("start")]
        for (name, value) in [("a", 0.0), ("a", 1), ("b", 0.5), ("a", 0.5), ("own", 0.5), ("own", 0), ("b", 1), ("own", 1), ("a", 1)] { view.publish(name, .double(value)); steps.append(look("\(name) \(value)")) }
        XCTAssertTrue(view.handle("fade", [.double(0)])); var between = 0
        for _ in 0 ..< 12 { _ = look(""); if case 0.05 ..< 0.95 = seen(made["one"]?.view.layer) { between += 1 }; RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05)) }
        steps += [look("faded"), "between \(between > 2)"]
        XCTAssertEqual(steps, try swiftDrawing("fade"))
        XCTAssertEqual(steps.filter { $0.hasSuffix(" hit") }.count, steps.count - 1, "\(steps)")
    }

    func testARevealAskedBeforeItsRowExistsComesWithTheRow() throws {
        let source = "state rows = []\nScrollView { VStack(spacing: 0) { for row in rows key row { Rect().frame(height: 30).id(\"r\" + str(row)) } } }"
        let view = try self.shown(openPage(source, width: 200, height: 90, trust: .app))
        view.revealWhenReady(id: "r30", flash: false); view.publish("rows", .list((0 ..< 60).map(Value.int))); view.updateNow()
        let end = Date(timeIntervalSinceNow: 2); while view.firstScroll()?.scrollOffset.y == 0, Date() < end { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02)) }
        XCTAssertGreaterThan(try XCTUnwrap(view.firstScroll()).scrollOffset.y, 0)
    }

    func testACallBarWaveIsDrawnOnTheRustPageAndKeepsItsMotion() throws {
        let view = try self.shown(openPage("state level = 0\nZStack { GlassWave(level: level, max: 1.5, rest: 32, colors: [\"#33c659\", \"#0078ff\"], flat: false).frame(width: 200, height: 80); Text(\"02:14\") }", width: 200, height: 80, trust: .app))
        let shapes = pieces(view.content).flatMap { [$0, $0.mask].compactMap { $0 as? CAShapeLayer } }
        let paths = shapes.compactMap(\.path); XCTAssertFalse(paths.isEmpty)
        view.publish("level", .double(1)); view.updateNow()
        for (isActive, now) in zip([true, false, true], stride(from: Date().timeIntervalSince1970 + 0.25, to: .infinity, by: 0.25)) {
            hold(LoomPlatformView.appIsActive, { isActive }) { LoomPlatformView.appIsActive = $0 }
            NotificationCenter.default.post(name: isActive ? NSApplication.didBecomeActiveNotification : NSApplication.didResignActiveNotification, object: nil)
            view.updateNow()
            XCTAssertEqual(view.frameClock.subscriberCount, isActive ? 1 : 0)
            let still = shapes.compactMap(\.path)
            _ = view.display.advance(to: now)
            view.updateNow()
            XCTAssertEqual(shapes.compactMap(\.path) != still, isActive)
        }
        XCTAssertTrue(shapes.contains { $0.superlayer != nil }); XCTAssertNotEqual(shapes.compactMap(\.path), paths)
    }

    func testTheHostTurnsTheGlassOfAWaveOff() throws {
        for isOn in [true, false] {
            hold(LoomGlassWaves.enabled, { isOn }) { LoomGlassWaves.enabled = $0 }
            let view = try self.shown(openPage("GlassWave(level: 1, rest: 32, seed: 5).frame(width: 200, height: 80)", width: 200, height: 80, trust: .app))
            let layers = pieces(view.renderer.root)
            XCTAssertGreaterThan(layers.count, 1)
            XCTAssertEqual(layers.contains { $0.compositingFilter as? String == "multiplyBlendMode" }, isOn && LoomGlassWaves.available, "\(isOn)")
        }
    }

    func testAPictureThatArrivesLaterIsShownWithoutTheSwiftRenderer() throws {
        let images = FakeImageSource(); images.synchronous = false
        images.identity = "delayed picture"
        let view = try self.shown(openPage(document: LoomCompiler.compile("state n = 1\nImage(\"peer:\\(n)\").frame(width: 40, height: 40)"), frame: CGRect(x: 0, y: 0, width: 60, height: 60), images: images, trust: .app, rendersInitially: false))
        func shown(_ layer: CALayer) -> [CGImage] {
            pieces(layer).compactMap { layer in
                guard let image = layer.contents, CFGetTypeID(image as CFTypeRef) == CGImage.typeID else { return nil }
                return (image as! CGImage)
            }
        }
        let root = view.renderer.root, first = FakeImageSource.image("a"), old = try XCTUnwrap(images.loads.last); XCTAssertTrue(shown(root).isEmpty)
        old.update(first, false); XCTAssertTrue(shown(root).last === first)
        view.publish("n", .int(2)); view.updateNow(); XCTAssertEqual(images.cancelled, ["peer:1"])
        let second = FakeImageSource.image("bb"); old.update(second, false); XCTAssertTrue(shown(root).last === first)
        XCTAssertEqual(images.loads.last?.name, "peer:2"); images.loads.last?.update(second, false); XCTAssertTrue(shown(root).last === second)
        images.ready = true; images.synchronous = true; view.publish("n", .int(3)); view.updateNow()
        XCTAssertEqual(images.loads.filter { $0.name == "peer:3" }.count, 1)
    }

    func testTheRowUnderThePointerIsColouredOnTheRustPage() throws {
        let source = "state n = 0\nVStack(spacing: 0) { for i in range(0, 3) { HStack { Rect().fill(\"#0000ff\").frame(width: 12, height: 12); Text(\"row \\(i) \\(n)\") }.padding(4).fillWidth().hoverColor(\"#ff0000\").cornerRadius(6).onTap { n += 1 }.id(\"r\\(i)\") } }"
        let view = try self.shown(openPage(source, width: 200, height: 90, trust: .app))
        func fills(_ layer: CALayer) -> [CALayer] { (layer.backgroundColor?.components == [1, 0, 0, 1] && layer.cornerRadius == 6 ? [layer] : []) + (layer.sublayers ?? []).flatMap(fills) }
        let root = try XCTUnwrap(view.layer), row = try XCTUnwrap(view.element(id: "r1")), frame = view.rect(of: row)
        send(.mouseMoved, to: view, CGPoint(x: frame.midX, y: frame.midY), clicks: 0, at: CACurrentMediaTime())
        view.updateNow()
        XCTAssertTrue(view.isLive)
        let shown = fills(root).filter { layer in sequence(first: layer, next: \.superlayer).allSatisfy { $0.opacity > 0 } }
        XCTAssertEqual(shown.map { view.renderer.root.convert($0.bounds, from: $0) }, [frame])
        view.set("n", .int(5)); view.updateNow()
        XCTAssertFalse(fills(root).filter { layer in sequence(first: layer, next: \.superlayer).allSatisfy { $0.opacity > 0 } }.isEmpty)
    }

    func testLateHostedPictureFactoryReplacesTheMissingAnswerOnce() throws {
        var asks = 0
        let view = try self.shown(openPage(document: LoomCompiler.compile(#"Media("still").frame(width: 40, height: 40)"#), frame: CGRect(origin: .zero, size: CGSize(width: 44, height: 44)), layers: { _ in asks += 1; return nil }, trust: .app, rendersInitially: false))
        let picture = CALayer()
        view.hostedLayers = { _ in asks += 1; return LoomHostedArtwork(picture, playsMedia: false) }
        view.updateNow()
        XCTAssertTrue(view.isLive)
        XCTAssertNotNil(picture.superlayer)
        XCTAssertEqual(asks, 2)
    }

    func testTheHandOverButtonsFollowsTheHostsSetting() throws {
        let page = try shown(openPage(Self.fixture("rust-page-changing-width"), width: 300, height: 240, trust: .app))
        let frame = try XCTUnwrap(page.pageRect(id: "target"))
        let point = CGPoint(x: frame.midX, y: frame.midY)
        for hand in [false, true, false] {
            hold(LoomMacPageView.buttonPointer, hand) { LoomMacPageView.buttonPointer = $0 }
            let cursor = page.session.pointer([.int(2), .double(point.x), .double(point.y), .null, .bool(false)], window: point, flags: 0, time: Date().timeIntervalSince1970)
            XCTAssertEqual(cursor?.cursor, hand ? "pointingHand" : "")
        }
        XCTAssertTrue(page.isLive && page.session.lazyForEaches.isEmpty)
    }

    func testRaisedGridHeaderStaysAboveNativeMediaDuringScroll() throws {
        let scene = EmptyControl(layerBacked: true); scene.view.layer?.backgroundColor = NSColor.white.cgColor
        let view = try hostedPage(Self.fixture("rust-raised-grid"), configure: {
            $0.setFrameSize(CGSize(width: 400, height: 520))
            $0.aboveNativesInScrolls = true; $0.setScrollInsets(top: 56, bottom: 0)
        }, media: { _, _ in scene })
        let scroll = try XCTUnwrap(view.firstScroll())
        for (i, offset) in [0, 60, 200, scroll.maxScrollOffset].enumerated() {
            view.scroll(scroll, toOffset: offset)
            let header = try LoomUITests.picture(of: XCTUnwrap(view.layer), CGRect(x: 0, y: 0, width: 384, height: 200), scale: 1)
            XCTAssertEqual(header, try swiftPixels("raised-\(i)", count: header.count), "offset \(offset)")
        }
        XCTAssertTrue(view.isLive)
        let root = view.renderer.root
        view.scroll(scroll, toOffset: 0); view.scroll(scroll, toOffset: 4)
        for step in 1...60 {
            let old = pieces(root).map { ($0, $0.position, $0.bounds, $0.contents as AnyObject?) }
            view.scroll(scroll, toOffset: CGFloat(4 + step))
            XCTAssertEqual(old.filter { $0.0.bounds != $0.2 || $0.0.position != $0.1 }.count, 1)
            XCTAssertTrue(old.allSatisfy { $0.0.contents as AnyObject? === $0.3 })
        }
        XCTAssertEqual(scroll.scrollPosition, 64)
    }

    private func redBox(in view: LoomMacPageView) throws -> CGRect {
        let width = Int(view.bounds.width), height = Int(view.bounds.height)
        let context = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        try XCTUnwrap(view.layer).render(in: context)
        let pixels = try XCTUnwrap(context.makeImage()?.dataProvider?.data) as Data
        let red = (0 ..< width * height).filter { (at: Int) -> Bool in pixels[at * 4] > 200 && pixels[at * 4 + 1] < 60 && pixels[at * 4 + 2] < 60 }
        return red.reduce(CGRect.null) { (box: CGRect, at: Int) -> CGRect in box.union(CGRect(x: at % width, y: height - 1 - at / width, width: 1, height: 1)) }
    }

    func testAScrollDrawsAnElementWithAScrollPathInItsNewPlace() throws {
        let source = "ZStack(alignment: .topLeading) { ScrollView { VStack(spacing: 10) { for row in rows { Rect().background(\"#808080\").frame(height: 40).fillWidth() } } }.fillWidth().fillHeight() Rect().background(\"#ff0000\").frame(width: 40, height: 20).offset(x: 10, y: 100).scrollPath(offset: 0, at: [0, 200], x: [10, 50], y: [100, 0], scale: [1, 0.5]) }.fillWidth().fillHeight()"
        let view = try self.shown(openPage("state rows = []\n" + source, width: 300, height: 240, state: ["rows": .list((0 ..< 40).map { .int($0) })], trust: .app))
        let scroll = try XCTUnwrap(view.firstScroll()), start = CGRect(x: 10, y: 100, width: 40, height: 20), middle = CGRect(x: 30, y: 50, width: 30, height: 15), end = CGRect(x: 50, y: 0, width: 20, height: 10)
        for (offset, box) in [(0.0, start), (100, middle), (200, end), (600, end), (100, middle), (0, start)] {
            view.scroll(scroll, toOffset: offset)
            XCTAssertEqual(try redBox(in: view), box, "scrolled by \(offset)")
        }
        XCTAssertTrue(view.isLive)
    }

    func testLazyRowResourcesDoNotLeaveEmptyRows() throws {
        let src = "import app\nmeta table = [\"margin\": 0.125, \"keep\": 1, \"padViewport\": true]\nstate rows = []\nScrollView(anchor: .bottom) { List(spacing: 0) { for row in rows key row.k { let b = app.rowData(row.k, row.r); if b { ZStack { Text(b.t) }.frame(height: row.h).fillWidth().background(b.svc ? \"#2266cc\" : \"#cc3322\").id(\"r\\(row.k)\") } else { Spacer().frame(height: row.h).fillWidth().id(\"e\\(row.k)\") } }.rowHeight(row.h) } }.fillWidth().fillHeight()"
        var leases: [Int: (life: LoomLazyRowLifetime, revision: Int)] = [:], misses: [String] = []
        let lib = LoomLibraries([LoomLibrary(name: "app", summary: "", functions: [LoomFunction("app.rowData", ["k", "r"], kind: .pure, access: .app, summary: "")])])
        var stepTag = "init"
        lib.implement("app.rowData") { args in
            guard let k = args[0].asInt, let revision = args[1].asInt, leases[k]?.revision == revision else {
                misses.append("\(stepTag) \(args)"); return .null
            }
            if k == 2000 && revision == 1 { return .null }
            return .record(["svc": .bool(k % 5 == 0), "t": .string(k % 5 == 0 ? "Day \(k / 5)" : "Message \(k)")])
        }
        let doc = try LoomCompiler.compile(src, libraries: lib), size = CGSize(width: 340, height: 480)
        let rows: [Value] = (0 ..< 2000).map { i in .record(["k": .int(i), "r": .int(1), "h": .double(i % 5 == 0 ? 28 : Double(36 + (i % 5) * 14))]) }
        var ctx = LoomUIContext(theme: .light, localize: { $0 }); ctx.libraries = lib
        let view = openPage(document: doc, context: ctx, initialState: ["rows": .list(rows)], frame: CGRect(origin: .zero, size: size), trust: .app, rendersInitially: false)
        view.configureTable(from: doc)
        XCTAssertTrue(view.bindRowResources(prepare: { life, val in
            guard let key = life.key.asInt, case let .record(row) = val, let revision = row["r"]?.asInt else { return XCTFail() }
            leases[key] = (life, revision)
        }, retire: { life in
            if let key = life.key.asInt, leases[key]?.life === life { leases[key] = nil }
        }))
        keepWindow(view).orderFrontRegardless()
        _ = view.prepareScale(.init(percent: 100, backing: 1))
        view.updateNow(); XCTAssertTrue(view.isLive)
        let scroll = try XCTUnwrap(view.firstScroll()), maxY = max(0, scroll.contentSize.height - scroll.frame.height)
        func pixels(_ layer: CALayer) throws -> (red: Int, blue: Int, empty: Int, bytes: Data) {
            let buf = try LoomUITests.picture(of: layer, layer.bounds, scale: 1, bytesPerRow: Int(size.width) * 4)
            var red = 0, blue = 0, empty = 0
            for i in stride(from: 0, to: buf.count, by: 4) {
                let message = buf[i] > 180 && buf[i + 1] < 80 && buf[i + 2] < 80, service = buf[i] < 80 && buf[i + 2] > 180
                if message { red += 1 }; if service { blue += 1 }
                if i % (4 * Int(size.width)) == 40, !message, !service { empty += 1 }
            }
            return (red, blue, empty, buf)
        }
        func compare(_ step: String) throws -> Int {
            XCTAssertEqual(view.isLive, true, step)
            let rust = try pixels(XCTUnwrap(view.layer))
            let counts: [Int] = try swiftDrawing("rows-\(step)")
            let swift = (red: counts[0], blue: counts[1], bytes: try swiftPixels("rows-\(step)", count: rust.bytes.count))
            XCTAssertGreaterThan(swift.blue, 1000, step); XCTAssertGreaterThan(swift.red, 80000, step)
            XCTAssertEqual(rust.blue, swift.blue, accuracy: 200, step); XCTAssertEqual(rust.red, swift.red, accuracy: 200, step)
            XCTAssertEqual(rust.bytes.count, swift.bytes.count, step)
            XCTAssertTrue(zip(rust.bytes, swift.bytes).allSatisfy { abs(Int($0) - Int($1)) <= 1 }, step)
            return rust.empty
        }
        for (si, y) in [maxY - 260, maxY - 900, maxY - 1700, maxY - 1200, maxY - 2200, maxY - 1500, maxY - 2600, maxY - 1800].enumerated() {
            stepTag = "scroll-\(si)"; view.scroll(scroll, toOffset: max(0, min(maxY, y)), animated: false)
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.02))
            XCTAssertEqual(try compare(stepTag), 0)
            let rev = si + 2
            let ops: [LoomListOp] = leases.keys.filter { $0.isMultiple(of: 5) }.sorted().map { k in
                leases[k]?.revision = rev
                return .update(key: .int(k), record: .record(["k": .int(k), "r": .int(rev), "h": .double(28)]), at: k)
            }
            stepTag = "update-\(si)"; XCTAssertTrue(view.runtime.applyListOps("rows", ops)); view.updateNow()
            XCTAssertEqual(try compare(stepTag), 0)
        }
        RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        XCTAssertEqual(try compare("settled"), 0)
        view.replaceTheme(.dark)
        let at = try XCTUnwrap(view.visibleRows().first { $0.rect.minY >= 0 }).index + 1
        func edit(_ op: LoomListOp, _ name: String, empty: Int = 0) throws {
            stepTag = name; XCTAssertTrue(view.runtime.applyListOps("rows", [op])); view.updateNow()
            XCTAssertEqual(try compare(name), empty, name)
        }
        try edit(.insert(at: at, record: .record(["k": .int(2000), "r": .int(1), "h": .double(28)])), "pending", empty: 28)
        XCTAssertNotNil(leases[2000]); leases[2000]?.revision = 2
        try edit(.patch(key: .int(2000), fields: ["r": .int(2)], at: at), "arrived")
        try edit(.remove(key: .int(2000), at: at), "removed")
        XCTAssertNil(leases[2000]); XCTAssertTrue(misses.isEmpty, "\(misses.count) reads without a lease: \(misses.prefix(8))")
    }

    func testHostedPictureSurvivesReattachmentRelayoutAndDashedBorders() throws {
        let art = CALayer(), picture = CALayer(), hosted = LoomHostedArtwork(art, playsMedia: false)
        art.addSublayer(picture)
        let source = "state shown = true\nstate dashed = false\nstate count = 0\nZStack { if shown { Media(\"own:picture\").frame(width: 40, height: 40) }\nText(\"count \\(count)\")\nif dashed { Rect().border(.red, 2, dash: [4, 2]).frame(width: 40, height: 20) } }"
        let view = try shown(openPage(document: LoomCompiler.compile(source), frame: CGRect(origin: .zero, size: CGSize(width: 120, height: 80)), layers: { $0.image == "own:picture" ? hosted : nil }, trust: .app, rendersInitially: false))
        func check(_ shown: Bool, _ step: String) {
            XCTAssertTrue(art.sublayers?.first === picture, "\(step): the layer of the host is empty")
            let above = Array(sequence(first: picture as CALayer, next: \.superlayer))
            XCTAssertEqual(above.contains { $0 === view.layer } && above.allSatisfy { $0.opacity > 0 && !$0.isHidden }, shown, step)
        }
        XCTAssertTrue(view.isLive)
        check(true, "opened")
        for turn in 1...2 {
            view.set("shown", .bool(false))
            view.updateNow()
            check(false, "left")
            view.set("shown", .bool(true))
            view.updateNow()
            check(true, "back")
            view.set("count", .int(turn))
            view.updateNow()
            check(true, "another value")
        }
        for turn in 1...2 {
            view.needsLayout = true
            view.updateNow()
            XCTAssertTrue(view.isLive)
            check(true, "drawn again")
            view.set("count", .int(turn))
            view.updateNow()
            check(true, "recount")
        }
        view.set("dashed", .bool(true))
        view.updateNow()
        check(true, "dashed")
        view.set("count", .int(1))
        view.updateNow()
        check(true, "dashed after a change")
        view.set("dashed", .bool(false))
        view.replaceTheme(.dark)
        view.updateNow()
        XCTAssertTrue(view.isLive)
        check(true, "plain")
    }

    func testALayerUsedAgainKeepsNothingOfItsFormerElement() throws {
        let source = try Self.fixture("rust-page-reuse")
        let view = try shown(openPage(source, width: 200, height: 160, trust: .app))
        func show(_ step: Int) { view.set("step", .int(step)); view.updateNow() }
        XCTAssertTrue(view.isLive)
        show(1)
        let context = try XCTUnwrap(CGContext(data: nil, width: 200, height: 160, bitsPerComponent: 8, bytesPerRow: 800, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        view.layer?.render(in: context)
        let picture = NSBitmapImageRep(cgImage: try XCTUnwrap(context.makeImage()))
        let red = (0 ..< 160).reduce(0) { sum, y in sum + (0 ..< 200).filter { x in picture.colorAt(x: x, y: y).map { $0.redComponent > 0.9 && $0.greenComponent < 0.1 && $0.blueComponent < 0.1 } == true }.count }
        XCTAssertGreaterThan(red, 4000)
        show(2)
        let pin = try XCTUnwrap(view.attachmentLayer(id: "pin")), row = try XCTUnwrap(view.element(id: "row"))
        pin.transform = CATransform3DMakeTranslation(0, 60, 0)
        let moving = view.attachmentLayers(id: row.style.id), flight = CABasicAnimation(keyPath: "position.y")
        flight.duration = 30; flight.isAdditive = true; flight.fromValue = 60; flight.toValue = 0
        XCTAssertFalse(moving.isEmpty)
        moving.forEach { $0.add(flight, forKey: "flight") }
        CATransaction.flush()
        show(3)
        let shown = try ["first", "second"].flatMap { id in
            let element = try XCTUnwrap(view.element(id: id))
            return view.attachmentLayers(id: element.style.id).flatMap(pieces)
        }
        XCTAssertGreaterThan(shown.count, 1)
        XCTAssertTrue(shown.allSatisfy { CATransform3DIsIdentity($0.transform) && ($0.animationKeys() ?? []).isEmpty })
    }

    private func withPicture(_ body: (LoomMacPageView, FakeImageSource, () throws -> CALayer) throws -> Void) throws {
        let images = FakeImageSource(), source = "state name = \"peer:1\"\nstate side = 40\nZStack(alignment: .topLeading) { ZStack { Image(name).fillWidth().fillHeight() }.frame(width: side, height: side) }.fillWidth().fillHeight()"
        images.synchronous = false
        let view = try shown(openPage(source, width: 200, height: 200, images: images, trust: .app))
        XCTAssertTrue(view.isLive)
        let root = try XCTUnwrap(view.layer)
        try body(view, images) {
            try XCTUnwrap(self.pieces(root).first { !$0.isHidden && $0.opacity > 0 && LoomMacKeptPaint($0) is ArrivingPicture })
        }
    }

    func testAResizedPictureStaysVisibleUntilItsNewSizeArrives() throws {
        try withPicture { view, images, picture in
            func shows(_ image: CGImage) throws -> Bool { try picture().contents as AnyObject? === image }
            let first = try picture(), small = try XCTUnwrap(images.loads.last), old = FakeImageSource.image("small"), late = FakeImageSource.image("late picture"), fresh = FakeImageSource.image("large picture")
            XCTAssertEqual(small.size, CGSize(width: 40, height: 40))
            small.update(old, false)
            XCTAssertTrue(try shows(old))

            view.set("side", .int(80))
            view.updateNow()
            let large = try XCTUnwrap(images.loads.last)
            XCTAssertEqual(large.size, CGSize(width: 80, height: 80))
            XCTAssertTrue(try shows(old), "the old picture is gone before the larger one is there")
            XCTAssertEqual(try picture().bounds.size, CGSize(width: 80, height: 80))
            small.update(late, false)
            XCTAssertTrue(try shows(old))
            large.update(fresh, false)
            XCTAssertTrue(try shows(fresh))
            small.update(late, false)
            XCTAssertTrue(try shows(fresh))

            view.set("side", .int(60))
            view.updateNow()
            XCTAssertTrue(try shows(fresh), "the old picture is gone before the smaller one is there")
            XCTAssertEqual(try picture().bounds.size, CGSize(width: 60, height: 60))
            XCTAssertEqual(images.loads.last?.size, large.size)
            XCTAssertTrue(try picture() === first)
        }
    }

    func testAnotherPictureInTheSamePlaceDoesNotShowTheOldOne() throws {
        for side in [40, 80] {
            try withPicture { view, images, picture in
                let one = try XCTUnwrap(images.loads.last), two = FakeImageSource.image("picture two")
                one.update(FakeImageSource.image("one"), false)
                XCTAssertNotNil(try picture().contents)
                view.set("side", .int(side))
                view.set("name", .string("peer:2"))
                view.updateNow()
                let next = try XCTUnwrap(images.loads.last)
                XCTAssertEqual(next.name, "peer:2")
                XCTAssertNil(try picture().contents)
                one.update(FakeImageSource.image("late picture"), false)
                XCTAssertNil(try picture().contents)
                next.update(two, false)
                XCTAssertTrue(try picture().contents as AnyObject? === two)
            }
        }
    }

    func testAPageSizedInsideALayoutPassIsShownInTheSamePicture() throws {
        final class Picture: CALayer { var taken: (() -> Void)?; override func display() { taken?() } }
        let source = "state rows = []\nScrollView(anchor: .bottom) { List(spacing: 0) { for item in rows key item.id { Rect().fill(item.color).frame(height: item.height).fillWidth() } } }"
        let rows = (0 ..< 300).map { Value.record(["id": .int($0), "height": .int(30 + $0 % 7 * 5), "color": .string("#4488ff")]) }
        let view = try openPage(source, width: 300, height: 400, state: ["rows": .list(rows)], trust: .app)
        let picture = Picture()
        let window = keepWindow(frame: view.frame)
        let host = try XCTUnwrap(window.contentView)
        host.addSubview(view)
        view.translatesAutoresizingMaskIntoConstraints = false
        let target = view.heightAnchor.constraint(equalToConstant: 400)
        NSLayoutConstraint.activate([target, view.widthAnchor.constraint(equalToConstant: 300)])
        window.orderFrontRegardless()
        try XCTUnwrap(view.layer).addSublayer(picture)
        var shown: [CGFloat?] = []
        picture.taken = { [weak view] in shown.append(view?.renderer.root.frame.height) }
        for height in [CGFloat](arrayLiteral: 437, 512, 371) {
            target.constant = height
            picture.setNeedsDisplay()
            CATransaction.flush()
            picture.displayIfNeeded()
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
            XCTAssertEqual(view.frame.height, height)
            XCTAssertEqual(shown.last, height)
        }
        XCTAssertEqual(shown.count, 3)
    }
}
#endif
