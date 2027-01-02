import AppKit
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI
import XCTest
import LoomCoreAnimationCA

final class PageProtectionTests: LoomUITestCase {
    private func pieces(_ layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(pieces) }

    func testAFieldOfTheAppKnowsTheLookOfItsPage() throws {
        let source = "state ground = \"#00000000\"\nTextField(\"Code\").secure(true).secretField(\"code\").background(ground).frame(width: 90, minHeight: 20)"
        final class Field: EmptyControl {
            var style: LoomMediaSlot?
            override func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) { style = element }
        }
        let host = Field()
        let context = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.textField], makeNativeControl: { _, _ in host })
        let page = try shown(openPage(document: LoomCompiler.compile(source + #".rich(["plainGrowing": true])"#), context: context, frame: CGRect(x: 0, y: 0, width: 120, height: 40), trust: .app))
        XCTAssertEqual(host.style?.background, .rgba(0))
        XCTAssertEqual(host.style?.minHeight, 20)
        page.set("ground", .string("#FF000080"))
        page.updateNow()
        XCTAssertEqual(host.style?.background, .rgba(0xFF00_0080))
        let view = try shown(openPage(source, width: 120, height: 40, trust: .app))
        let field = try XCTUnwrap(view.elements(where: { $0.kind == .textField }).first)
        XCTAssertEqual(field.style.background, .rgba(0))
        XCTAssertEqual(field.style.minHeight, 20)
        view.set("ground", .string("#FF000080"))
        view.updateNow()
        XCTAssertEqual(view.elements(where: { $0.kind == .textField }).first?.style.background, .rgba(0xFF00_0080))
    }

    func testUpdatingAPlainFieldPreservesTheActiveCompositionOnTheRustPage() throws {
        let view = try shown(openPage(Self.fixture("rust-composing-field"), width: 240, height: 64, state: ["draft": .string("a😀b")], trust: .app))
        let window = try XCTUnwrap(view.window)
        let field = try XCTUnwrap(view.element(id: "draft")), width = field.frame.width
        XCTAssertTrue(view.focusField(id: "draft"))
        XCTAssertTrue(window.firstResponder === view)
        view.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0), replacementRange: NSRange(location: 1, length: 2))
        var composed = view.editing?.body
        XCTAssertEqual(composed?.text(), "aにb")
        let marked = view.markedRange(), selected = view.selectedRange(), undo = view.undoManager
        let canUndo = undo?.canUndo
        func publish(_ name: String, _ value: Value) { view.publish(name, value); view.updateNow() }
        let baseline = try XCTUnwrap(view.text.fieldBaseline(field, height: field.frame.height)), original = try XCTUnwrap(view.pageRect(id: "draft"))
        let proposal = CGSize(width: 220, height: 96)
        XCTAssertEqual(view.measurePage(in: proposal), original.size)
        XCTAssertEqual(view.pageRect(id: "draft"), original)
        view.runtime.environment = DefaultEnvironment(strings: ["Language.Name": "Arabic"])
        view.userInterfaceLayoutDirection = .rightToLeft; view.replaceTheme(.dark)
        window.setContentSize(CGSize(width: 300, height: 80)); _ = view.prepareScale(.init(percent: 100, backing: view.text.scale == 2 ? 1 : 2))
        publish("wide", .int(190))
        XCTAssertTrue(window.firstResponder === view && view.focusedFieldId == "draft")
        XCTAssertTrue(view.markedRange().location != NSNotFound); XCTAssertEqual(view.markedRange(), marked); XCTAssertEqual(view.selectedRange(), selected)
        XCTAssertTrue(view.undoManager === undo); XCTAssertEqual(view.undoManager?.canUndo, canUndo)
        let resized = try XCTUnwrap(view.element(id: "draft"))
        XCTAssertEqual(resized.frame.width, width + 50, accuracy: 1)
        XCTAssertEqual(try XCTUnwrap(view.text.fieldBaseline(resized, height: resized.frame.height)), baseline, accuracy: 0.75)
        XCTAssertEqual(view.theme.color(resized.effectiveForeground, default: "text"), LoomTheme.dark.color(nil, default: "text"))
        XCTAssertEqual(try XCTUnwrap(view.pageRect(id: "draft")).midX, 150, accuracy: 1)
        XCTAssertEqual(view.measurePage(in: proposal), try XCTUnwrap(view.pageRect(id: "draft")).size)
        XCTAssertTrue(view.markedRange().location != NSNotFound)
        view.unmarkText()
        publish("draft", .string("updated"))
        var replaced = view.editing?.body
        XCTAssertEqual(replaced?.text(), "updated")
        publish("shown", .bool(false))
        XCTAssertNil(view.pageRect(id: "draft"))
        XCTAssertNil(view.textInputResponder(id: "draft"))
        publish("shown", .bool(true))
        view.insertText("late", replacementRange: NSRange(location: 0, length: 7))
        XCTAssertEqual(view.value(of: "draft"), .string("updated"))
        XCTAssertEqual(view.element(id: "draft")?.style.text, "updated")
    }

    func testMovingAProtectedGroupRechecksItsMask() throws {
        let source = "state x = 0\nHStack { Rect().frame(width: 20, height: 20).fill(.red).flightSource(\"private\").preventsCapture().offset(x: x); Text(\"Visible\").id(\"open\").flightSource(\"public\") }"
        let view = try shown(openPage(source, width: 220, height: 80, trust: .app))
        let group = try XCTUnwrap(pieces(view.renderer.root).first(where: LoomCaptureMask.blocks))
        group.mask = nil
        XCTAssertTrue(group.isHidden)
        group.mask = CALayer()
        view.set("x", .int(12)); view.updateNow()
        XCTAssertTrue(group.isHidden || group.superlayer == nil || LoomCaptureMask.blocks(group))
        XCTAssertNil(view.session.handle?.observe([.string("flightSource"), .string("private")]))
        XCTAssertNotNil(view.session.handle?.observe([.string("flightSource"), .string("public")]))
        XCTAssertNotNil(view.pageRect(id: "open"))
    }

    func testProtectedEditorStaysOnTheRustPageAcrossEditsThemeAndResize() throws {
        let view = try shown(openPage(Self.fixture("rust-protected-search"), width: 280, height: 80, trust: .app))
        let window = try XCTUnwrap(view.window)
        let field = view.secretField("password")
        let left = try XCTUnwrap(view.elements(where: { $0.kind == .textField }).first).frame.minX
        XCTAssertTrue(field.focus())
        view.insertText("typed", replacementRange: NSRange(location: 0, length: 0))
        view.replaceTheme(.dark); window.setContentSize(CGSize(width: 360, height: 80)); view.updateNow()
        XCTAssertTrue(field.isAttached)
        XCTAssertEqual(try XCTUnwrap(view.elements(where: { $0.kind == .textField }).first).frame.minX, left + 40)
        XCTAssertEqual(view.secretField("password").text, "typed")
        let dust = try XCTUnwrap(pieces(view.renderer.root).compactMap { $0 as? CAEmitterLayer }.first)
        let frame = try XCTUnwrap(view.pageRect(id: "phrase")), text = try XCTUnwrap(dust.superlayer)
        XCTAssertGreaterThan(dust.bounds.width, 0); XCTAssertNil(text.contents)
        view.renderer.dustFrozen = true; XCTAssertEqual(dust.speed, 0)
        click(view, CGPoint(x: frame.midX, y: frame.midY)); view.updateNow()
        XCTAssertNil(dust.superlayer); XCTAssertNotNil(text.contents)
        XCTAssertEqual(view.element(id: "search")?.style.borderWidth, 1)
    }

    func testHostedKeyFieldsKeepTheirResponderAndInkWhenThePageResizes() throws {
        hold(LoomMacPageView.readsSensitive, { true }) { LoomMacPageView.readsSensitive = $0 }
        let view = try shown(openPage(Self.fixture("rust-hosted-key-fields"), width: 300, height: 100, trust: .app))
        let window = try XCTUnwrap(view.window)
        let code = try XCTUnwrap(view.accessibilityChildren()?.compactMap { $0 as? LoomAccessibilityElement }.first { $0.accessibilityRole() == .group && $0.accessibilityChildren()?.count == 5 })
        let cell = try XCTUnwrap(code.accessibilityChildren()?.dropFirst(2).first as? LoomAccessibilityElement)
        cell.setAccessibilityFocused(true)
        view.replaceTheme(.dark)
        window.setContentSize(CGSize(width: 380, height: 100))
        view.updateNow()
        XCTAssertTrue(window.firstResponder === view)
        XCTAssertTrue(cell.isAccessibilityFocused())
        XCTAssertEqual(pieces(view.renderer.root).filter { $0.cornerRadius == 10 }.map(\.borderWidth), [0, 0, 1, 0, 0])
        let time = try XCTUnwrap(view.pageRect(id: "time")).insetBy(dx: -1, dy: -1)
        XCTAssertEqual(pieces(view.renderer.root).filter { $0.contents != nil && time.contains($0.convert($0.bounds, to: view.renderer.root)) }.count, 3)
    }

    func testPathFollowsReducedMotionWithoutAnEnvironmentSlot() throws {
        hold(LoomAccessibilityDisplay.reduceMotion, { true }) { LoomAccessibilityDisplay.reduceMotion = $0 }
        let view = try shown(openPage(#"Text("AB").alongPath(rect: [0, 0, 80, 40], speed: 10)"#, width: 80, height: 40, trust: .app))
        XCTAssertTrue(view.isLive)
        XCTAssertEqual(view.frameClock.subscriberCount, 0)
        XCTAssertFalse(pieces(view.renderer.root).contains { $0.animation(forKey: TextPathLetters.animationKey) != nil })
        LoomAccessibilityDisplay.reduceMotion = { false }
        LoomAccessibilityDisplay.refresh()
        view.updateNow()
        XCTAssertTrue(pieces(view.renderer.root).contains { $0.animation(forKey: TextPathLetters.animationKey) != nil }, "path did not start")
        XCTAssertEqual(view.frameClock.subscriberCount, 1)
    }

    func testSpoilerDustStopsWhenThePageJoinsAnInactiveWindow() throws {
        let view = try openPage(#"Rect().frame(width: 80, height: 40).particles(style: "spoiler", stationary: true, revealed: false)"#, width: 80, height: 40, trust: .app)
        XCTAssertEqual(view.frameClock.subscriberCount, 1)
        keepWindow(view, style: .titled)
        view.updateNow()
        XCTAssertEqual(view.frameClock.subscriberCount, 0)
    }

    func testParticlesAndSpoilerDustLeaveSwiftLayoutAsleep() throws {
        hold(LoomFrameClock.assumeVisible, true) { LoomFrameClock.assumeVisible = $0 }
        let view = try shown(openPage(Self.fixture("rust-page-particles"), width: 100, height: 100, trust: .app))
        view.window?.orderFrontRegardless()
        view.refreshInlinePlayback()
        XCTAssertTrue(view.isLive)
        let emitters = pieces(view.renderer.root).compactMap { $0 as? CAEmitterLayer }
        XCTAssertEqual(emitters.count, 1)
        let emitter = try XCTUnwrap(emitters.first), scroll = try XCTUnwrap(view.firstScroll())
        XCTAssertEqual(emitter.speed, 1); XCTAssertEqual(emitter.emitterCells?.count, 1)
        for (offset, speed) in [(10, 1), (50, 0), (0, 1)] { view.scroll(scroll, toOffset: CGFloat(offset)); view.updateNow(); XCTAssertEqual(emitter.speed, Float(speed)) }
        let cover = CALayer(); cover.backgroundColor = NSColor.black.cgColor; emitter.superlayer?.addSublayer(cover)
        for (pad, speed) in [(0, 1), (200, 0)] { cover.frame = emitter.frame.insetBy(dx: -CGFloat(pad), dy: -CGFloat(pad)); view.refreshInlinePlayback(); XCTAssertEqual(emitter.speed, Float(speed)) }
        cover.removeFromSuperlayer(); view.refreshInlinePlayback(); XCTAssertEqual(emitter.speed, 1)
        view.isHidden = true; XCTAssertEqual(emitter.speed, 0); view.isHidden = false
        view.effectBudget = .plugin; view.updateNow()
        XCTAssertTrue(view.isLive)
        let bounded = pieces(view.renderer.root).compactMap { $0 as? CAEmitterLayer }
        XCTAssertEqual(bounded.map(\.birthRate), [0])
    }

    func testSpokenCommandsExpireAcrossAReorderAndRemoval() throws {
        let view = try shown(openPage("state rows = [1,2]\nstate count = 0\nVStack(spacing: 0) { for row in rows key row { Text(\"Same\").frame(width: 100, height: 40).accessibilityAction(count == 0 ? [\"Choose\"] : [\"Delete\"]) { count += row } }; Text(\"hidden value\").accessibility(role: \"sensitive\"); Spacer() }", width: 100, height: 120, trust: .app))
        func rows() throws -> [LoomAccessibilityElement] {
            view.updateNow(); XCTAssertTrue(view.isLive)
            return try XCTUnwrap(view.accessibilityChildren() as? [LoomAccessibilityElement]).filter { $0.accessibilityLabel() == "Same" }
        }
        var calls = 0
        view.hostAccessibilityActions[#selector(NSAccessibilityProtocol.accessibilityPerformPress)] = { calls += 1; return false }
        XCTAssertFalse(view.accessibilityPerformPress()); XCTAssertEqual(calls, 1)
        let old = try rows(), second = try XCTUnwrap(old.last), held = try XCTUnwrap(second.accessibilityCustomActions()?.first)
        XCTAssertEqual(old.count, 2)
        view.set("rows", .list([.int(2), .int(1)]))
        let moved = try XCTUnwrap(rows().first), removed = try XCTUnwrap(moved.accessibilityCustomActions()?.first)
        XCTAssertTrue(moved === second); XCTAssertEqual(held.handler?(), false)
        view.set("rows", .list([.int(1)]))
        let fresh = try XCTUnwrap(rows().first)
        XCTAssertEqual(removed.handler?(), false); XCTAssertEqual(view.value(of: "count"), .int(0))
        let choose = try XCTUnwrap(fresh.accessibilityCustomActions()?.first)
        XCTAssertEqual(choose.handler?(), true); XCTAssertEqual(view.value(of: "count"), .int(1))
        XCTAssertEqual(choose.handler?(), false); XCTAssertEqual(view.value(of: "count"), .int(1))
    }

    func testSpokenRightsExpireWhenThePageMovesOn() throws {
        let view = try shown(openPage("state count = 0\nVStack(spacing: 0) { Text(\"\\(count)\"); Rect().frame(width: 100, height: 40).accessibilityLabel(\"Add\").onTap { count += 1 } }", width: 100, height: 120, trust: .app))
        func add() throws -> LoomAccessibilityElement {
            view.updateNow(); XCTAssertTrue(view.isLive)
            return try XCTUnwrap((view.accessibilityChildren() as? [LoomAccessibilityElement])?.first { $0.accessibilityLabel() == "Add" })
        }
        let press = #selector(NSAccessibilityElement.accessibilityPerformPress), held = try add()
        XCTAssertTrue(held.isAccessibilitySelectorAllowed(press))
        view.set("count", .int(5)); view.updateNow()
        XCTAssertFalse(held.isAccessibilitySelectorAllowed(press))
        XCTAssertFalse(held.accessibilityPerformPress()); XCTAssertEqual(view.value(of: "count"), .int(5))
        XCTAssertTrue(try add().isAccessibilitySelectorAllowed(press))
    }

    func testOpeningFieldsAndPlanes() throws {
        let secure = try shown(openPage(Self.fixture("rust-page-secure-time"), width: 220, height: 100, trust: .app))
        XCTAssertEqual(secure.elements(where: { $0.kind == .textField }).first?.frame.width, 170)
        let time = try XCTUnwrap(secure.pageRect(id: "time")).insetBy(dx: -1, dy: -1)
        XCTAssertEqual(pieces(secure.content).filter { $0.contents != nil && time.contains($0.convert($0.bounds, to: secure.content)) }.count, 3)
        let plane = try shown(openPage("Rect().fill(.accent).aboveNatives()", width: 80, height: 60))
        XCTAssertNotNil(plane.display.upperRoot.superlayer)
        let lifted = try shown(openPage("ScrollView { VStack(spacing: 0) { Rect().fill(.accent).frame(height: 40).aboveNatives().id(\"up\"); Rect().frame(height: 400) } }", width: 120, height: 160))
        lifted.scroll(try XCTUnwrap(lifted.firstScroll()), by: 30)
        XCTAssertEqual(lifted.pageRect(id: "up")?.minY, -30)
        for list in ["", "ScrollView { List { for n in range(50) key n { Rect().frame(height: 20) } } }"] {
            let bar = try shown(openPage("state q = \"update\"\nZStack { \(list)\nVStack { SearchField(\"Hint\", text: $q).frame(height: 30).id(\"f\") }.aboveNatives() }", width: 200, height: 60, trust: .app))
            for text in ["more", "less"] {
                XCTAssertNotNil(bar.display.upperRoot.superlayer)
                XCTAssertNotNil(bar.textInputResponder(id: "f"))
                bar.set("q", .string(text))
                bar.updateNow()
            }
        }
        let search = try shown(openPage(Self.fixture("rust-page-search-list"), width: 240, height: 200))
        XCTAssertNotNil(search.textInputResponder(id: "query"))
        XCTAssertEqual(search.pageRect(id: "row3"), CGRect(x: 0, y: 160, width: 240, height: 40))
        search.scroll(try XCTUnwrap(search.firstScroll()), by: 90)
        XCTAssertEqual(search.pageRect(id: "row3")?.minY, 70)
        let rows = try shown(openPage(Self.fixture("rust-page-keyed-buttons"), width: 80, height: 60))
        rows.publish("rows", .list([.record(["id": .int(7), "body": .string("seven")])]))
        rows.updateNow()
        XCTAssertNil(rows.element(id: "r0"))
        XCTAssertEqual((rows.accessibilityChildrenThroughScrollAreas().first as? NSAccessibilityElement)?.accessibilityRole(), .button)
        XCTAssertNotNil(rows.element(id: "r7"))
    }

    func testRustOnlyKeepsPageAfterLayoutAndDrawingRequests() throws {
        let view = try shown(openPage(#"state w = 30\#nZStack { Rect().fill(.accent).frame(width: w, height: 20).id("probe") }.id("canvas")"#, width: 160, height: 80, trust: .app))
        XCTAssertNotNil(view.element(id: "probe"))
        XCTAssertNotNil(view.snapshot(id: "canvas", scale: 1))
        view.set("w", .int(60)); view.setFrameSize(CGSize(width: 180, height: 80)); view.updateNow()
        XCTAssertTrue(view.isLive); XCTAssertEqual(view.pageRect(id: "probe")?.width, 60)
        XCTAssertEqual(view.runtime.stats.evaluations, 0)
    }

    func testRustScrollDeliversCallbacks() throws {
        let view = try shown(openPage("state y = 0\non liveScroll(phase, offset, id, time) { y = offset }\nScrollView { List { for i in range(200) key i { Text(\"item\").frame(height: 44) } } }", width: 200, height: 120, trust: .app))
        var seen: [CGFloat] = []
        view.followPageScroll { seen.append($0.scrollOffset.y) }
        let stop = view.followScrolls { [weak view] in seen.append(view?.pageScroll?.scrollOffset.y ?? .nan) }
        defer { stop() }
        view.scrollWheel(with: wheel(dy: -200, phase: 1), at: CGPoint(x: 80, y: 60))
        view.updateNow()
        XCTAssertEqual(seen, [200, 200]); XCTAssertEqual(view.value(of: "y")?.asInt, 200); XCTAssertTrue(view.session.lazyForEaches.isEmpty)
    }

    func testDropOnScrolledRustRowLeavesSwiftRowsAsleep() throws {
        let view = try shown(openPage(Self.fixture("rust-page-drop-rows"), width: 200, height: 120, trust: .app))
        let window = try XCTUnwrap(view.window)
        view.scroll(try XCTUnwrap(view.firstScroll()), by: 200)
        view.updateNow()
        XCTAssertTrue(view.registeredDraggedTypes.contains(.fileURL))
        window.orderFrontRegardless()
        CATransaction.flush()
        let drag = ShieldDraggingInfo(files: ["/tmp/row.txt"], location: view.convert(CGPoint(x: 45, y: 20), to: nil), window: window)
        XCTAssertEqual(view.draggingEntered(drag), .copy); XCTAssertEqual(view.value(of: "over"), .int(5))
        XCTAssertTrue(view.performDragOperation(drag)); XCTAssertEqual(view.value(of: "dropped"), .list([.int(5), .string("/tmp/row.txt")]))
        XCTAssertEqual(view.value(of: "over"), .int(-1)); XCTAssertTrue(view.session.lazyForEaches.isEmpty)
    }

    func testAccessibilityHitTestSegmentFramesAndMenusStayOnTheRustPage() throws {
        let src = try Self.fixture("rust-segment-menus")
        let view = try shown(openPage(src, width: 320, height: 140, trust: .app))
        XCTAssertTrue(view.isLive)
        let roots = try XCTUnwrap(view.accessibilityChildren() as? [LoomAccessibilityElement])
        let button = try XCTUnwrap(roots.first { $0.accessibilityRole() == .button })
        let group = try XCTUnwrap(roots.first { $0.accessibilityRole() == .tabGroup })
        let items = try XCTUnwrap(group.accessibilityChildren()).compactMap { $0 as? LoomAccessibilityElement }.filter { $0.segment != nil }
        XCTAssertEqual(items.map { $0.accessibilityLabel() ?? "" }, ["One", "Two"])
        let second = try XCTUnwrap(group.accessibilityChildren()).compactMap { $0 as? LoomAccessibilityElement }.filter { $0.segment != nil }
        XCTAssertTrue(zip(items, second).allSatisfy { $0 === $1 })
        let buttonFrame = button.accessibilityFrame(), tabFrame = items[1].accessibilityFrame()
        XCTAssertFalse(buttonFrame.isEmpty); XCTAssertFalse(tabFrame.isEmpty)
        XCTAssertTrue(view.accessibilityHitTest(CGPoint(x: buttonFrame.midX, y: buttonFrame.midY)) as AnyObject? === button)
        XCTAssertTrue(view.accessibilityHitTest(CGPoint(x: tabFrame.midX, y: tabFrame.midY)) as AnyObject? === items[1])
        XCTAssertTrue(button.accessibilityPerformShowMenu())
        view.updateNow()
        XCTAssertEqual(view.value(of: "picked"), .int(-1))
        XCTAssertGreaterThan(view.value(of: "mx")?.asDouble ?? -1, 0)
        XCTAssertTrue(items[1].accessibilityPerformShowMenu())
        view.updateNow()
        XCTAssertEqual(view.value(of: "picked"), .int(1))
        let segments = try XCTUnwrap(view.elements(where: { $0.kind == .segments }).first)
        XCTAssertTrue(items[0].accessibilityPerformShowMenu())
        view.updateNow()
        XCTAssertEqual(view.value(of: "picked"), .int(0))
        XCTAssertTrue(segments.style.overlapping && view.session.handle != nil)
        view.set("hide", .bool(true)); view.updateNow()
        XCTAssertNil(group.accessibilityChildren())
        XCTAssertTrue(group.direct === view)
        XCTAssertEqual(group.accessibilityRole(), .tabGroup)
    }
}
