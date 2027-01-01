import AppKit
import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class DocumentModalTests: XCTestCase {
    private final class QuietWindow: NSWindow {
        var key = false
        override var isKeyWindow: Bool { key || super.isKeyWindow }
        override func sendEvent(_ event: NSEvent) {}
    }

    private final class Field: NSView { override var acceptsFirstResponder: Bool { true } }

    private final class Morph: LoomDocumentModalMorphing {
        var isOpening = true
        var presentedOpeningFrame: NSRect?
        var log: [String] = []
        func retarget(to modal: NSRect, contentSize: CGSize) { log.append("retarget") }
        func cancel() { log.append("cancel") }
    }

    private let previous = LoomDocumentModal.host
    private let previousMotion = LoomModalMorph.reduceMotion

    override func tearDown() {
        LoomDocumentModal.host = previous
        LoomModalMorph.reduceMotion = previousMotion
        super.tearDown()
    }

    private func window(height: CGFloat = 400) -> QuietWindow {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 500, height: height))
        root.wantsLayer = true
        return QuietWindow(root)
    }

    private func sheet(width: Int = 200, height: Int = 120, header: Int = 0, _ facts: LoomRecord = ["animated": false]) throws -> TestSheet {
        TestSheet(Field(frame: NSRect(x: 0, y: 0, width: width, height: height)), try LoomCompiler.compile("""
        state modal = nil
        state requested = nil
        ZStack(alignment: .topLeading) {
            ZStack {
                Spacer().fillWidth().fillHeight().id("modal.page")
                Media("modal:content").fillWidth().fillHeight().id("modal.content")
            }.frame(width: requested[0], height: requested[1] + \(header)).id("modal.container")
        }.fillWidth().fillHeight()
        """), facts, state: ["requested": [.int(width), .int(height)]])
    }

    private func sheet(from control: NSView, in window: NSWindow) throws -> TestSheet {
        let sheet = try sheet([:])
        LoomModalMorphContext.withSource(host: control) { sheet.open(in: window) }
        return sheet
    }

    private func press(_ code: UInt16, in window: NSWindow) throws {
        let event = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
                                                   context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: code))
        XCTAssertTrue(event.window === window)
        NSApplication.shared.sendEvent(event)
    }

    func testVisualEffectSourceRestoresItsVisibility() {
        let view = NSView(frame: .zero)
        view.addSubview(NSVisualEffectView(frame: .zero))
        for hidden in [false, true] {
            view.isHidden = hidden
            let restore = LoomDocumentModal.hideSource(view)
            XCTAssertTrue(view.isHidden)
            restore()
            XCTAssertEqual(view.isHidden, hidden)
        }
    }

    func testASheetStopsThePlayersOfThePageItCoversAndStartsThemAgain() throws {
        final class Player: LoomNativePlaybackControl {
            let view = NSView(frame: .zero)
            var playable: [Bool] = []
            func update(_ element: Element, theme: LoomTheme, animated: Bool) {}
            func setPlayable(_ playable: Bool) { self.playable.append(playable) }
        }
        hold(LoomFrameClock.assumeVisible, true) { LoomFrameClock.assumeVisible = $0 }
        let document = try LoomCompiler.compile("VStack { VStack { Media(\"film\").frame(width: 30, height: 30) }.id(\"row\") }.fillWidth().fillHeight()")
        for choice in ["off", "covered"] {
            for ancestor in [nil, "row"] as [String?] {
                let window = window(), root = try XCTUnwrap(window.contentView), player = Player(), hosted = TestPlayer(key: "film", playbackVisibleAncestorID: ancestor)
                window.key = true
                var context = LoomUIContext(theme: .light, localize: { $0 })
                context.platform.directPage = choice
                let app = LoomApplicationPage(id: "covered", document: document, context: context, initialState: [:], frame: root.bounds,
                                              media: ancestor == nil ? { _, _ in player } : nil, layers: ancestor == nil ? nil : { _ in hosted }, trust: .app)
                defer { app.page?.close(); window.close() }
                root.addSubview(app.platformView)
                app.startSources()
                app.platformView.updateNow()
                awaitMain()
                func plays() -> Bool? { ancestor == nil ? player.playable.last : hosted.playable.last }
                XCTAssertEqual(plays(), true, choice)
                let sheet = TestSheet(Field(frame: .zero), try LoomCompiler.compile("state modal = nil ZStack { Media(\"modal:content\").id(\"modal.content\") }.fillWidth().fillHeight().background(\"#202020\")"))
                sheet.open(in: window)
                XCTAssertEqual(plays(), false, choice)
                app.platformView.updateNow()
                XCTAssertEqual(plays(), false, choice)
                sheet.close()
                XCTAssertEqual(plays(), true, choice)
            }
        }
    }

    func testDismissingStackedModalsRestoresTheResponderInTheirWindow() throws {
        let window = window(), below = try sheet(), top = try sheet()
        window.key = true
        let root = try XCTUnwrap(window.contentView)
        let form = LoomView(document: try LoomCompiler.compile("""
        on key(name) { emit("bad") }
        state name = ""
        TextField("Name", text: $name).frame(width: 160, height: 24).id("name")
        """), frame: root.bounds, trust: .app)
        root.addSubview(form)
        form.updateNow()
        let field = try XCTUnwrap(form.textField(for: try XCTUnwrap(form.element(id: "name"))))
        XCTAssertTrue(window.makeFirstResponder(field))
        XCTAssertNotNil(field.currentEditor())
        [below, top].forEach { $0.open(in: window) }
        XCTAssertFalse(form.handleTaking("key", [.string("escape")]))
        XCTAssertTrue(window.firstResponder === top.content)
        top.close()
        XCTAssertTrue(window.firstResponder === below.content)
        below.close()
        XCTAssertTrue(window.firstResponder === field.currentEditor())
        XCTAssertNotNil(field.currentEditor())
    }

    func testASheetThatGrowsKeepsItsContentAndThePressInIt() throws {
        let window = window(height: 1000), below = try sheet(), sheet = try sheet(width: 360, height: 727, header: 36), content = sheet.content
        let action = LoomView(document: try LoomCompiler.compile(#"Rect().fill(.accent).fillWidth().fillHeight().onTap { emit("chosen") }.id("primary")"#), theme: .light, frame: CGRect(x: 0, y: 0, width: 160, height: 44), trust: .app)
        var calls: [String] = []
        action.onEmit = { name, _ in calls.append(name) }
        content.addSubview(action)
        defer { sheet.close(); below.close() }
        below.open(in: window)
        for height: CGFloat in [727, 871] {
            let page = CGRect(x: 0, y: 0, width: 360, height: height + 36)
            if height == 727 { window.orderFront(nil); sheet.open(in: window) } else { sheet.set(["requested": [360, .double(height)]]) }
            awaitMain()
            XCTAssertTrue(content.isDescendant(of: sheet.box))
            XCTAssertEqual(sheet.sheet.frame.pageFrame, page)
            XCTAssertEqual(sheet.sheet.frame.boxFrame, page)
            XCTAssertEqual(sheet.box.frame, page)
            XCTAssertEqual(content.frame, page)
            action.updateNow()
            action.rustPage?.flushPendingSync()
            XCTAssertEqual(action.rustPage?.isLive, true)
            let frame = try XCTUnwrap(action.visiblePopoverAnchor("primary")), point = CGPoint(x: frame.midX, y: frame.midY)
            XCTAssertTrue(window.contentView?.hitTest(action.convert(point, to: nil)) === action)
            send(height == 727 ? .leftMouseDown : .leftMouseUp, to: action, point, at: ProcessInfo.processInfo.systemUptime)
            XCTAssertEqual(calls, height == 727 ? [] : ["chosen"])
            XCTAssertEqual(sheet.events, ["opens", "appears", "appeared"])
            XCTAssertTrue(window.contentView?.hitTest(content.convert(CGPoint(x: page.midX, y: page.midY), to: nil)) === content)
        }
        let host = sheet.box
        (host.element, host.page) = (nil, nil)
        XCTAssertTrue(host.hitTest(CGPoint(x: host.frame.midX, y: host.frame.midY)) === host)
    }

    func testAPageThatGrowsItsSheetFillsItAtOnce() throws {
        let window = window(height: 1000), sheet = try sheet(width: 320, height: 300), content = sheet.content
        let source = try String(contentsOf: URL(fileURLWithPath: #filePath).deletingLastPathComponent().deletingLastPathComponent().appendingPathComponent("Fixtures/scroll-beside-growing-field.loom"), encoding: .utf8)
        let page = LoomView(document: try LoomCompiler.compile(source), theme: .light, frame: content.bounds)
        page.autoresizingMask = [.width, .height]
        content.addSubview(page)
        defer { sheet.close() }
        window.orderFront(nil); sheet.open(in: window)
        page.updateNow()
        awaitMain()
        var last: CGFloat = 0
        page.onUpdate = { [unowned page] _ in
            guard let scroll = page.firstScroll() else { return }
            let height = page.heightOutside(scroll) + scroll.contentSize.height
            guard height != last else { return }
            last = height
            sheet.set(["requested": [320, .double(height)]])
        }
        for field in [55, 72, 89, 40] {
            page.set("field", .int(field))
            awaitMain(after: 0.3)
            let size = CGSize(width: 320, height: field + 260)
            XCTAssertEqual(sheet.sheet.frame.pageFrame.size, size)
            XCTAssertEqual(content.frame.size, size)
            XCTAssertEqual(page.frame.size, size)
            XCTAssertEqual(page.rustPage?.laidOutSize, size)
        }
    }

    func testASheetAppearsAndLeavesItsWindow() throws {
        let window = window(), sheet = try sheet()
        sheet.open(in: window)
        let view: any LoomPageView = sheet.view
        XCTAssertTrue(view.superview === window.contentView)
        XCTAssertEqual(view.frame, NSRect(x: 0, y: 0, width: 500, height: 400))
        XCTAssertTrue(window.firstResponder === sheet.content)
        XCTAssertTrue(sheet.content.isDescendant(of: view))
        sheet.close()
        XCTAssertEqual(sheet.events, ["opens", "appears", "appeared", "closes", "closed"])
        XCTAssertNil(view.superview)
        XCTAssertFalse(LoomDocumentModal.presented.contains { $0 === sheet })
        XCTAssertFalse(window.isVisible)
    }

    func testAClipRestsUnderAModalThatHidesItAndGoesOnWhenTheModalBeginsToClose() throws {
        let assumed = LoomFrameClock.assumeVisible, window = window(), root = try XCTUnwrap(window.contentView), player = TestPlayer(key: "clip")
        defer { LoomFrameClock.assumeVisible = assumed }
        (LoomFrameClock.assumeVisible, window.key) = (true, true)
        let page = openPage(document: try LoomCompiler.compile("Media(\"clip\").frame(width: 40, height: 40)"), frame: root.bounds, trust: .app)
        page.hostedLayers = { _ in player }
        root.addSubview(page)
        page.updateNow()
        page.refreshInlinePlayback()
        XCTAssertEqual(player.playable.last, true)
        for (fill, plays) in [("#10101080", true), ("#101010", false)] {
            let sheet = TestSheet(Field(frame: .zero), try LoomCompiler.compile("state modal = nil ZStack { Media(\"modal:content\").id(\"modal.content\") }.fillWidth().fillHeight().background(\"\(fill)\")"))
            sheet.open(in: window)
            page.refreshInlinePlayback()
            XCTAssertEqual(player.playable.last, plays, fill)
            sheet.page?.close()
            XCTAssertEqual(player.playable.last, true, fill)
        }
    }

    func testKeysGoToTheTopModalOfTheirWindowOnly() throws {
        let window = window(), other = self.window(), below = try sheet(), above = try sheet(), elsewhere = try sheet()
        func asked() -> [Int] { [below, above, elsewhere].map { $0.events.filter { $0 == "askEscape" }.count } }
        for sheet in [below, above] { sheet.open(in: window) }
        elsewhere.open(in: other)
        try press(53, in: window)
        XCTAssertEqual(asked(), [0, 1, 0])
        try press(53, in: other)
        XCTAssertEqual(asked(), [0, 1, 1])
        above.close()
        try press(53, in: window)
        XCTAssertEqual(asked(), [1, 1, 1])
        below.close()
        elsewhere.close()
        try press(53, in: window)
        XCTAssertEqual(asked(), [1, 1, 1])
    }

    func testAModalOpensBelowAnOverlayAndInItsParent() throws {
        let window = window(), root = try XCTUnwrap(window.contentView), overlay = try sheet(["animated": false, "overlay": true]), sheet = try sheet(), nested = try self.sheet()
        overlay.open(in: window)
        sheet.open(in: window)
        let order = try [sheet, overlay].map { try XCTUnwrap(root.subviews.firstIndex(of: $0.view)) }
        XCTAssertEqual(order, order.sorted())
        XCTAssertEqual(LoomDocumentModal.accessibilityChildren(of: root), [sheet.view, overlay.view])
        let parent = NSView(frame: NSRect(x: 40, y: 30, width: 300, height: 200))
        root.addSubview(parent)
        nested.open(in: window, covering: parent)
        XCTAssertTrue(nested.view.superview === parent)
        XCTAssertEqual(nested.view.frame.size, parent.bounds.size)
        [nested, sheet, overlay].forEach { $0.close() }
        XCTAssertEqual(root.subviews, [parent])
    }

    func testAModalGrowsFromItsControlAndLandsInItAgain() throws {
        let window = window(), root = try XCTUnwrap(window.contentView)
        let control = NSView(frame: NSRect(x: 20, y: 30, width: 80, height: 40))
        control.wantsLayer = true
        root.addSubview(control)
        var requests: [LoomDocumentModal.MorphRequest] = []
        let morph = Morph()
        var host = LoomDocumentModal.Host()
        host.controlShape = { _ in (7, LoomModalMorph.allCorners) }
        LoomModalMorph.reduceMotion = { false }
        host.morph = {
            requests.append($0)
            return morph
        }
        LoomDocumentModal.host = host
        let sheet = try sheet(from: control, in: window)
        XCTAssertEqual(requests.count, 1)
        XCTAssertEqual(requests.first?.opening, true)
        XCTAssertEqual(requests.first?.control, sheet.view.convert(control.bounds, from: control))
        XCTAssertEqual(requests.first?.controlCornerRadius, 7)
        XCTAssertEqual(control.layer?.opacity, 0)
        sheet.set(["requested": [240, 160]])
        XCTAssertEqual(morph.log, ["retarget"])
        sheet.page?.close()
        XCTAssertEqual(requests.count, 2)
        XCTAssertEqual(requests.last?.opening, false)
        XCTAssertEqual(requests.last?.control, requests.first?.control)
        XCTAssertNil(requests.last?.liveControl)
        XCTAssertEqual(morph.log, ["retarget", "cancel"])
        requests.last?.completion()
        XCTAssertEqual(control.layer?.opacity, 1)
        XCTAssertEqual(sheet.events.suffix(2), ["closes", "closed"])
        requests = []
    }

    func testAControlOfTwoModalsIsThereAgainAfterTheLastOne() throws {
        let window = window(), control = NSView(frame: NSRect(x: 20, y: 30, width: 80, height: 40))
        control.wantsLayer = true
        control.layer?.opacity = 0.7
        window.contentView?.addSubview(control)
        var landings: [() -> Void] = []
        var host = LoomDocumentModal.Host()
        LoomModalMorph.reduceMotion = { false }
        host.morph = {
            landings.append($0.completion)
            return Morph()
        }
        LoomDocumentModal.host = host
        let sheets = try (0 ..< 2).map { _ in try sheet(from: control, in: window) }
        for (sheet, opacity) in zip(sheets, [Float(0), 0.7]) {
            XCTAssertEqual(control.layer?.opacity, 0)
            sheet.page?.close()
            landings.last?()
            XCTAssertEqual(control.layer?.opacity, opacity)
        }
        landings = []
    }
}
