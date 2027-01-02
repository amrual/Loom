import AppKit
import LoomBridge
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI
import XCTest
import LoomCoreAnimationCA

final class PageInputChangeTests: LoomUITestCase {
    private static let rows = Value.list((0 ..< 200).map { .record(["id": .int($0), "body": .string("row \($0)")]) })

    func testButtonAndContextMenuKeepThePageDeferred() throws {
        for menu in [false, true] {
            let page = try shown(openPage(Self.fixture("rust-page-button-menu"), width: 300, height: 240, trust: .app))
            let frame = page.rect(of: try XCTUnwrap(page.element(id: "button"))), point = CGPoint(x: frame.midX, y: frame.midY)
            let location = try page.requiredPopoverLocation("button")
            XCTAssertThrowsError(try page.requiredPopoverLocation("missing")) { XCTAssertEqual($0 as? LoomPageFailure, .absent) }
            if menu { page.rightMouseDown(with: event(page, .rightMouseDown, point)) } else { click(page, point) }
            XCTAssertEqual(location(), frame)
            XCTAssertEqual(page.value(of: "picked"), .int(menu ? 2 : 1))
            XCTAssertTrue(page.isLive && page.session.lazyForEaches.isEmpty)
        }
    }

    #if DEBUG
    func testSegmentsContextMenuAndNaturalSizeStayOnTheRustPage() throws {
        let page = try shown(openPage(Self.fixture("rust-page-measure"), width: 300, height: 240, trust: .app))
        let slots = try segmentSelection(page, "s").slots, frame = page.rect(of: try XCTUnwrap(page.element(id: "s")))
        XCTAssertEqual(slots.count, 3)
        XCTAssertEqual(slots, try swiftDrawing("segments"))
        guard slots.count == 3 else { return }
        for index in [1, 2] {
            let point = CGPoint(x: frame.minX + slots[index].midX, y: frame.midY)
            page.rightMouseDown(with: event(page, .rightMouseDown, point))
            XCTAssertEqual(page.value(of: "picked"), .int(index))
        }
        page.rightMouseDown(with: event(page, .rightMouseDown, CGPoint(x: frame.midX, y: frame.maxY + 20)))
        XCTAssertTrue(page.element(id: "s")?.renderObject is LoomRowReference)

        page.set("hint", .string("Hold to record voice. Click to switch to video."))
        let want: CGSize = try swiftDrawing("menu-size"), got = LoomMenuLayout.naturalSize(page)
        XCTAssertGreaterThan(got.width, 0); XCTAssertGreaterThan(got.height, 0)
        XCTAssertEqual(got.width, want.width, accuracy: 0.5); XCTAssertEqual(got.height, want.height, accuracy: 0.5)
        XCTAssertTrue(page.isLive && page.session.lazyForEaches.isEmpty)
    }
    #endif

    private func wordPoint(in view: LoomMacPageView, id: String) throws -> CGPoint {
        let text = try XCTUnwrap(view.element(id: id)), box = try XCTUnwrap(view.text.box(text, maxWidth: text.frame.width)), frame = view.rect(of: text)
        let origin = TextLayer.origin(box, bounds: frame, inset: text.style.padding, align: text.style.textAlign)
        let x = CTLineGetOffsetForStringIndex(try XCTUnwrap(box.lines.first), 2, nil)
        return CGPoint(x: frame.minX + origin.x + box.origins[0].x + x, y: frame.minY + origin.y + box.size.height / 2)
    }

    func testTextSelectionAndHoverKeepThePageDeferred() throws {
        let page = try shown(openPage(#"Text("label").selectable().id("title")"#, width: 300, height: 240, trust: .app))
        let point = try wordPoint(in: page, id: "title")
        page.mouseMoved(with: event(page, .mouseMoved, point))

        for kind in [NSEvent.EventType.leftMouseDown, .leftMouseUp] { send(kind, to: page, point, clicks: 2, at: CACurrentMediaTime()) }
        XCTAssertEqual(page.selectedPageText?.text, "label")
        XCTAssertTrue(page.isLive && page.session.lazyForEaches.isEmpty)
    }

    private func key(_ view: LoomMacPageView, _ code: UInt16, _ text: String = "", flags: NSEvent.ModifierFlags = []) throws {
        view.keyDown(with: try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: ProcessInfo.processInfo.systemUptime, windowNumber: view.window?.windowNumber ?? 0,
                                                          context: nil, characters: text, charactersIgnoringModifiers: text, isARepeat: false, keyCode: code)))
    }

    func testRoutedKeyKeepsThePageDeferred() throws {
        for body in ["Text(total)", "ScrollView { List { for n in range(100) key n { Text(total).frame(height: 40) }.rowHeight(40) } }"] {
            let page = try shown(openPage("state total = 0\n\(body)\non key(name) { total += 1 }", width: 300, height: 240, trust: .app))
            let before = page.text.layouts
            page.routesKeys = true; try key(page, 124, "\u{f703}")
            XCTAssertEqual(page.value(of: "total"), .int(1))
            XCTAssertEqual(page.text.layouts, before)
            XCTAssertTrue(page.isLive && page.session.lazyForEaches.isEmpty)
        }
    }

    #if DEBUG
    func testLivePageAnswersHitFrameAndStyleAfterADeferredChange() throws {
        let hidden = try shown(openPage(#"VStack { Rect().frame(width: 20, height: 10).hidden(true).id("hidden") }"#, width: 300, height: 240, trust: .app))
        XCTAssertNil(hidden.pageRect(id: "hidden", skipHidden: true))
        XCTAssertTrue(hidden.isLive && hidden.session.lazyForEaches.isEmpty)
        let page = try shown(openPage(Self.fixture("rust-page-changing-width"), width: 300, height: 240, trust: .app))
        for wide in [false, true] {
            page.set("wide", .bool(wide))
            page.updateNow()
            let frame = try XCTUnwrap(page.pageRect(id: "target"))
            XCTAssertEqual(frame.size, CGSize(width: wide ? 120 : 40, height: 30))
            XCTAssertEqual(page.element(id: "target")?.frame.size, frame.size)
            XCTAssertEqual(frame, try swiftDrawing("wide-\(wide)"))
            XCTAssertNotNil(page.snapshot(id: "target", scale: 2))
            XCTAssertEqual(page.pageRect(id: "target"), frame)
            XCTAssertEqual(page.visualStyle(ofElement: "target")?.opacity, (wide ? 0.75 : 0.25))
            for x in [frame.minX - 2, frame.midX, frame.maxX + 2] {
                let point = CGPoint(x: x, y: frame.midY)
                XCTAssertEqual(page.hasControl(at: point), frame.contains(point))
            }
        }
        XCTAssertTrue(page.isLive && page.session.lazyForEaches.isEmpty)
    }
    #endif

    func testRenderedRowFramesFollowTheRustViewport() throws {
        let source = #"ScrollView { List(spacing: 0) { for i in range(100) key i { Rect().fillWidth().frame(height: 30).id("r\(i)") }.rowHeight(30) } }.id("rows")"#
        let view = try shown(openPage(source, width: 200, height: 120, trust: .app))
        let scroll = try XCTUnwrap(view.firstScroll())
        for (theme, index) in [(LoomTheme.light, 0), (.dark, 12)] {
            view.replaceTheme(theme)
            view.updateNow()
            view.scroll(scroll, toOffset: CGFloat(index * 30))
            let layout = try XCTUnwrap(view.rowLayout(in: scroll.style.id))
            XCTAssertEqual(layout.count, 100)
            XCTAssertEqual(layout.displayedKeys.first { $0.value == .int(index) }?.key, index)
            XCTAssertEqual(layout.rowOffsets[index], CGFloat(index * 30))
            let row = try XCTUnwrap(view.renderedRows().first { $0.key == .int(index) })
            XCTAssertEqual(row.rect, view.pageRect(id: "r\(index)"))
            XCTAssertEqual(row.rect.minY, 0)
            let target = try XCTUnwrap(view.element(id: "r\(index)"))
            for other in index + 1 ... index + 3 { XCTAssertNotNil(view.element(id: "r\(other)")) }
            XCTAssertTrue(view.element(id: "r\(index)") === target)
            XCTAssertEqual(view.deepestElement(at: CGPoint(x: row.rect.midX, y: row.rect.midY)) { $0.style.id.hasPrefix("r") }?.style.id, "r\(index)")
            XCTAssertEqual(layout.displayedKeys[index], .int(index))
        }
    }

    func testHitsUseDisplayedNamesAndPressStyles() throws {
        let source = #"VStack { Rect().frame(width: 60, height: 20).fill(.accent).id("child").onTap {} }.id("outer").onDrag {}"#
        let view = try shown(openPage(source, width: 200, height: 80, trust: .app))
        let point = CGPoint(x: 100, y: 40)
        for theme in [LoomTheme.light, .dark] {
            view.replaceTheme(theme)
            view.updateNow()
            XCTAssertEqual(view.hitID(at: point) { _ in true }, "child")
            XCTAssertEqual(view.hitID(at: point) { $0 == "outer" }, "outer")
            XCTAssertNil(view.hitID(at: .zero) { $0 == "child" })
            XCTAssertNil(view.hitQuery("hitPress", point))
            XCTAssertNotNil(view.hitQuery("hitPressOrTap", point))
            XCTAssertEqual(view.hitID(at: point) { _ in true }, "child")
            XCTAssertNotNil(view.attachmentLayer(id: "child"))
            XCTAssertTrue(view.hitsDrag(at: point))
            XCTAssertFalse(view.hitsHorizontalScroll(at: point))
        }
    }

    func testNamedLookupsStayOnTheDisplayedPage() throws {
        let view = try shown(openPage(Self.fixture("rust-page-named-control"), width: 200, height: 80, trust: .app))
        for (theme, locked) in [(LoomTheme.light, false), (.light, true), (.dark, false), (.dark, true)] {
            view.replaceTheme(theme)
            view.updateNow()
            view.set("locked", .bool(locked))
            view.updateNow()
            let child = view.element(id: "child")
            XCTAssertEqual(child?.style.disabled, locked)
            XCTAssertEqual(view.pageRect(id: "child"), CGRect(x: 85, y: 35, width: 30, height: 10))
            XCTAssertNotNil(view.attachmentLayer(id: "child"))
            XCTAssertNil(view.visualStyle(ofElement: "absent"))
            XCTAssertNil(view.pageRect(id: "absent"))
        }
    }

    #if DEBUG
    func testLivePageAnswersKeyframesFromUpdatedState() throws {
        let page = try shown(openPage(Self.fixture("rust-page-updated-keyframes"), width: 300, height: 240, trust: .app))
        page.set("change", .bool(true))
        page.updateNow()
        let expected = try XCTUnwrap(page.element(id: "flight")?.style.keyframes)
        XCTAssertEqual(expected.values["opacity"], [1, 0.2])
        XCTAssertEqual(String(describing: expected), try swiftDrawing("flight"))
        let layer = CALayer()
        XCTAssertTrue(page.playKeyframes(of: "flight", onto: layer))
        let opacity = try XCTUnwrap((layer.animationKeys() ?? []).compactMap { layer.animation(forKey: $0) as? CAKeyframeAnimation }.first { $0.keyPath == "opacity" })
        XCTAssertEqual(opacity.values as? [Double], expected.values["opacity"])
        XCTAssertTrue(page.isLive && page.session.lazyForEaches.isEmpty)
    }

    func testRustTextHitAndFindUseTheSameWord() throws {
        let page = try shown(openPage(#"VStack { Text("alpha beta").selectable().id("a"); Text("beta").id("b") }"#, width: 300, height: 240, trust: .app))
        let point = try wordPoint(in: page, id: "a")
        let hit = try XCTUnwrap(page.deepestElement(at: point) { $0.kind == .text })
        XCTAssertEqual(hit.style.id, "a")
        let location: CGPoint = try swiftDrawing("text-hit")
        XCTAssertEqual(CGPoint(x: point.x - hit.frame.minX, y: point.y - hit.frame.minY), location)
        try assertFind(page, ["beta": 2], segments: swiftDrawing("text-segments"))
        XCTAssertEqual(try swiftDrawing("text-omissions") as [String], [])
        XCTAssertTrue(page.isLive && page.session.lazyForEaches.isEmpty)
    }

    func testReadingVisibleRowsDoesNotHydrateTheSwiftList() throws {
        let source = try Self.fixture("rust-page-keyed-buttons")
        for body in [source, source.replacingOccurrences(of: ".onTap", with: #".tooltip(item.body).hoverColor(.accent).accessibilityAction(["Choose"]) { picked = item.id + 10 }.onTap"#)] {
            let page = try shown(openPage(body, width: 300, height: 240, state: ["rows": Self.rows], trust: .app))
            func spoken(_ view: LoomMacPageView) throws -> [NSAccessibilityElement] {
                let area = try XCTUnwrap(view.accessibilityChildren()?.first as? NSAccessibilityElement)
                XCTAssertEqual(area.accessibilityRole(), .scrollArea)
                return try XCTUnwrap(area.accessibilityChildren() as? [NSAccessibilityElement]).filter { !$0.accessibilityFrame().isEmpty }
            }
            let measures = page.text.layouts
            let actual = try spoken(page)
            XCTAssertFalse(actual.isEmpty)
            XCTAssertEqual(actual.map { $0.accessibilityLabel() }, try swiftDrawing("labels-\(body == source)"))
            XCTAssertEqual(actual.map { $0.accessibilityRole()?.rawValue }, try swiftDrawing("roles-\(body == source)"))
            XCTAssertEqual(actual.map { $0.accessibilityFrame().size }, try swiftDrawing("sizes-\(body == source)"))
            let first = try XCTUnwrap(actual.first), frame = first.accessibilityFrame()
            let item = page.accessibilityHitTest(CGPoint(x: frame.midX, y: frame.midY)) as? NSAccessibilityElement
            XCTAssertTrue(first === item); XCTAssertEqual(page.text.layouts, measures)
            if body != source {
                let action = try XCTUnwrap(first.accessibilityCustomActions()?.first)
                XCTAssertEqual(action.handler?(), true); XCTAssertEqual(page.value(of: "picked"), .int(10))
            }
            XCTAssertTrue(first.accessibilityPerformPress())
            XCTAssertEqual(page.value(of: "picked"), .int(0))
            XCTAssertTrue(page.isLive && page.session.lazyForEaches.isEmpty)
        }
    }
    #endif

    func testAButtonThatComesLaterIsFoundUnderThePointer() throws {
        let source = "state shown = false\nstate n = 0\nZStack(alignment: .topLeading) {\n Text(\"title\").margin(leading: 90, top: 10)\n if shown { Button { Text(\"<\") }.frame(width: 30, height: 30).pressScale(1.03).id(\"late\").margin(leading: 10, top: 10).transition(\"fade|fade\").onTap { n += 1 } }\n}"
        let view = try shown(openPage(source, width: 200, height: 60, trust: .app))
        view.backgroundToken = "clear"
        let point = CGPoint(x: 25, y: 25)
        XCTAssertFalse(view.pageTakesClick(at: point)); XCTAssertNil(view.hitID(at: point) { _ in true })
        view.publish("shown", .bool(true)); view.updateNow()
        XCTAssertTrue(view.pageTakesClick(at: point)); XCTAssertEqual(view.hitID(at: point) { _ in true }, "late")
        view.publish("shown", .bool(false)); view.updateNow()
        XCTAssertFalse(view.pageTakesClick(at: point)); XCTAssertNil(view.hitID(at: point) { _ in true })
    }

    func testDeferredSwiftLayoutSupportsClickAccessibilityAndText() throws {
        let items = Value.list((0 ..< 120).map { .record(["id": .int($0), "body": .string("row \($0) " + String(repeating: "word ", count: 1 + ($0 % 5) * 6))]) })
        func labels(_ items: [Any]) -> [String] { items.flatMap { ($0 as? NSAccessibilityElement).map { [$0.accessibilityLabel(), $0.accessibilityValue() as? String].compactMap { $0 } + labels($0.accessibilityChildren() ?? []) } ?? [] } }
        let src = "state rows = []\nstate picked = -1\nScrollView { List(spacing: 4) { for item in rows key item.id { HStack { Text(item.body).id(\"t\\(item.id)\") }.padding(8).fillWidth().onTap { picked = item.id }.id(\"r\\(item.id)\") } } }"
        let view = try shown(openPage(src, width: 300, height: 240, state: ["rows": items], trust: .app))
        XCTAssertTrue(view.isLive); XCTAssertTrue(view.session.lazyForEaches.isEmpty)
        let scroll = try XCTUnwrap(view.firstScroll())
        view.scroll(scroll, toOffset: 1600, animated: false)
        _ = view.runtime.applyListOps("rows", [.patch(key: .int(5), fields: ["body": .string("updated 5")], at: 5)])
        view.updateNow()

        let shown = try XCTUnwrap(view.visibleRows().first); XCTAssertGreaterThan(shown.index, 10)
        click(view, CGPoint(x: 150, y: shown.rect.minY + 14))
        XCTAssertEqual(view.value(of: "picked"), .int(shown.index))
        view.scroll(scroll, toOffset: 2400, animated: false)
        let shownForText = try XCTUnwrap(view.visibleRows().first)
        XCTAssertNotNil(view.element(id: "t\(shownForText.index)"))
        XCTAssertTrue(labels(view.accessibilityChildren() ?? []).contains { $0.hasPrefix("row \(shownForText.index) ") })
        view.scroll(scroll, toOffset: 800, animated: false)
        let shownForAx = try XCTUnwrap(view.visibleRows().first)
        XCTAssertTrue(labels(view.accessibilityChildren() ?? []).contains { $0.hasPrefix("row \(shownForAx.index) ") })
    }

    func testFocusedSegmentsKeepArrowsBeforeWindowShortcuts() throws {
        let view = try shown(openPage(#"""
        state tab = 0
        Segments(titles: ["One", "Two"], binding: $tab).onChange { emit("pick", newValue) }
        on key(name) { emit("shortcut", name) }
        """#, width: 200, height: 56, trust: .app))
        var calls: [String] = []
        view.routesKeys = true
        view.window?.orderFrontRegardless()
        view.onEmit = { name, _ in calls.append(name) }
        try key(view, 48, "\t")
        XCTAssertTrue(view.reservesNavigationKey("right"))
        XCTAssertFalse(view.reservesNavigationKey("up"))
        try key(view, 124, "\u{f703}")
        try key(view, 126, "\u{f700}")
        XCTAssertEqual(calls, ["pick", "shortcut"])
        XCTAssertEqual(view.value(of: "tab"), .int(1))
        XCTAssertTrue(view.isLive)
    }

    func testBackTabAndDeletionDoNotChangeKeyRecipients() throws {
        let source = #"""
        state rows = [1, 2, 3]
        VStack { for i in rows key i { Rect().frame(width: 80, height: 40).onTap { emit("pick", i) }.disabled(i == 2).id("same") } }
        """#
        let view = try shown(openPage(source, width: 160, height: 180, trust: .app))
        let window = try XCTUnwrap(view.window)
        var calls: [Value] = []
        view.onEmit = { _, args in calls += args }
        try key(view, 48, "\t")
        var ring = view.session.handle?.observe([.string("tabRing")])
        XCTAssertNotNil(ring?.count())
        let first = try XCTUnwrap(ring?.rect())
        try key(view, 48, "\t")
        ring = view.session.handle?.observe([.string("tabRing")])
        XCTAssertNotNil(ring?.count())
        XCTAssertGreaterThan(try XCTUnwrap(ring?.rect()).minY, first.maxY)
        try key(view, 48, "\t", flags: .shift)
        window.setContentSize(CGSize(width: 180, height: 220)); view.updateNow()
        try key(view, 36, "\r")
        view.set("rows", .list([.int(2), .int(3)])); view.updateNow()
        try key(view, 53, "\u{1b}")
        XCTAssertNil(view.session.handle?.observe([.string("tabRing")]))
        XCTAssertEqual(calls, [.int(1)])
        XCTAssertTrue(view.isLive)
    }

    func testRenderedTextSearchStaysOnTheRustPage() throws {
        let content = String(repeating: "row \u{1F600} note ", count: 160)
        let tall = try shown(openPage("ScrollView { Text(\"start\u{fffc}\(content)\").font(size: 16).frame(width: 240).selectable() }", width: 300, height: 100, trust: .app))
        try assertFind(tall, ["note": 160], lastStart: 6)

        let page = try shown(openPage("state value = \"old target\"\nScrollView { VStack(spacing: 0, alignment: .leading) { Rect().frame(height: 60) Text(value).selectable() Rect().frame(height: 180) } }", width: 140, height: 154, trust: .app))
        try assertFind(page, ["target": 1])
        var revision = page.session.handle?.observe([.string("revision")])
        let before = try XCTUnwrap(revision?.integer(8))
        page.set("value", .string("new text")); page.updateNow()
        revision = page.session.handle?.observe([.string("revision")])
        XCTAssertNotEqual(revision?.integer(8), before)
        try assertFind(page, ["target": 0])
    }

    func testHorizontalSwipeAndPagerStayOnTheRustPage() throws {
        let src = try Self.fixture("rust-horizontal-swipe")
        let view = try shown(openPage(src, width: 140, height: 154, trust: .app))
        let owns = { (x: CGFloat, y: CGFloat) in view.ownsHorizontalSwipe(atWindowPoint: view.convert(CGPoint(x: x, y: y), to: nil), edgeZone: { _ in 20 }) }
        XCTAssertTrue(owns(70, 17))
        XCTAssertTrue(owns(70, 54))
        XCTAssertTrue(owns(130, 94))
        XCTAssertFalse(owns(70, 94))
        XCTAssertFalse(owns(70, 134))
        let pager = try shown(openPage("state page = 0\nPager(selection: $page) { Text(\"a\") Text(\"b\") }", width: 140, height: 154, trust: .app))
        XCTAssertFalse(pager.pagerBlocksSwipeBack)
        pager.set("page", .int(1)); pager.updateNow()
        XCTAssertTrue(pager.pagerBlocksSwipeBack)
    }

    func testAClickAfterAResizeOrAChangeLeavesTheSwiftLayoutAsleep() throws {
        let view = try shown(openPage(Self.fixture("rust-page-clicks"), width: 200, height: 60, trust: .app)), measures = view.text.layouts
        func check(_ sum: Int) throws {
            for id in ["scaled", "plain"] {
                view.updateNow()
                let frame = try XCTUnwrap(view.pageRect(id: id)), point = CGPoint(x: frame.midX, y: frame.midY)
                send(.mouseMoved, to: view, point, at: CACurrentMediaTime())
                click(view, point)
            }
            XCTAssertEqual(view.value(of: "n"), .int(sum)); XCTAssertEqual(view.text.layouts, measures, "\(sum)")
        }
        view.setFrameSize(CGSize(width: 260, height: 90)); try check(11)
        view.publish("wide", .bool(true)); try check(22)
    }
}
