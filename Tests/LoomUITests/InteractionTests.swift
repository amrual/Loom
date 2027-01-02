import AppKit
import XCTest
import LoomCompiler
import LoomCore
import LoomTools
@_spi(LoomTools) @testable import LoomUI

final class InteractionTests: LoomUITestCase {
    private func makeView(_ source: String, window: NSWindow, images: LoomImageSource? = nil) throws -> LoomMacPageView {
        let doc = try LoomCompiler.compile(source)
        let view = openPage(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 300, height: 400), images: images)
        window.contentView = view
        view.updateNow()
        return view
    }

    private func window() -> NSWindow {
        keepWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 400))
    }

    private func rgba(_ image: CGImage, x: Int, y: Int) -> [UInt8] {
        var data = [UInt8](repeating: 0, count: 4)
        let ctx = CGContext(data: &data, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(image, in: CGRect(x: -x, y: -(image.height - 1 - y), width: image.width, height: image.height))
        return data
    }

    let source = try! InteractionTests.fixture("interaction-source")

    private func pointerEvent(_ type: NSEvent.EventType, in view: LoomMacPageView, at point: CGPoint,
                              modifiers: NSEvent.ModifierFlags = []) throws -> NSEvent {
        let window = try XCTUnwrap(view.window)
        return try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(point, to: nil),
            modifierFlags: modifiers, timestamp: 0, windowNumber: window.windowNumber, context: nil,
            eventNumber: 0, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1))
    }

    private let volumeSlider = try! InteractionTests.fixture("interaction-volume-slider")

    func testTabRevealsTheFocusedButtonThroughNestedScrollViews() throws {
        let window = window()
        let view = try makeView(Self.fixture("interaction-tab-reveals-the-focused-button-through-nested-scroll-views"), window: window)
        let first = try XCTUnwrap(view.element(id: "first"))
        let nested = try XCTUnwrap(view.element(id: "nested"))
        let inner = try XCTUnwrap(view.element(id: "inner"))
        let outer = try XCTUnwrap(view.element(id: "outer"))
        XCTAssertEqual(inner.scrollOffset.y, 0)
        XCTAssertEqual(outer.scrollOffset.y, 0)
        XCTAssertGreaterThan(view.absoluteFrame(nested).minY, view.absoluteFrame(outer).maxY)

        XCTAssertTrue(view.automationKey("tab"))
        XCTAssertTrue(view.automationKey("tab"))
        XCTAssertTrue(try XCTUnwrap(spokenElement(view, of: nested)).isAccessibilityFocused())
        XCTAssertEqual(inner.scrollOffset.y, 104)
        XCTAssertEqual(outer.scrollOffset.y, 148)
        let visible = view.absoluteFrame(nested)
        XCTAssertTrue(view.absoluteFrame(inner).contains(visible))
        XCTAssertTrue(view.absoluteFrame(outer).contains(visible))

        XCTAssertTrue(view.automationKey("shift+tab"))
        XCTAssertTrue(try XCTUnwrap(spokenElement(view, of: first)).isAccessibilityFocused())
        XCTAssertEqual(outer.scrollOffset.y, 0)
    }

    func testFocusRingFollowsTheFocusedButtonThroughScrollingAndReflow() throws {
        let window = window()
        let view = try makeView(Self.fixture("interaction-focus-ring-follows-the-focused-button-through-scrolling-and-reflow"), window: window)
        let list = try XCTUnwrap(view.element(id: "list"))
        let send = try XCTUnwrap(view.element(id: "send"))
        XCTAssertTrue(view.automationKey("tab"))
        var ring: CGRect? {
            var reply = view.session.handle?.observe([.string("tabRing")])
            guard reply?.count() != nil else { return nil }
            return reply?.rect()
        }

        view.scroll(list, by: 60)
        _ = view.readElements()
        XCTAssertEqual(ring, view.absoluteFrame(send).insetBy(dx: -3, dy: -3))

        view.runtime.set("inserted", .bool(true))
        view.updateNow()
        _ = view.readElements()
        XCTAssertEqual(ring, view.rect(of: send).insetBy(dx: -3, dy: -3))
        XCTAssertEqual(ring?.minY, 77)

        view.scroll(list, by: 300)
        XCTAssertNil(ring)

        view.scroll(list, by: -300)
        XCTAssertNotNil(ring)

        view.runtime.set("concealed", .bool(true))
        view.updateNow()
        XCTAssertNil(ring)
    }

    func testDisablingAPressedButtonPreventsActivationOnRelease() throws {
        let window = window()
        let view = try makeView(Self.fixture("pointer-disabled-release"), window: window)
        let button = try XCTUnwrap(view.element(id: "send"))
        let frame = view.rect(of: button)
        let point = CGPoint(x: frame.midX, y: frame.midY)
        view.mouseDown(with: try pointerEvent(.leftMouseDown, in: view, at: point))
        view.runtime.set("locked", .bool(true))
        view.updateNow()
        XCTAssertTrue(button.style.disabled)
        view.mouseUp(with: try pointerEvent(.leftMouseUp, in: view, at: point))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "sends"), .int(0))
    }

    func testDisablingPressedSegmentsLeavesTheSelection() throws {
        let window = window()
        let view = try makeView(Self.fixture("interaction-disabling-pressed-segments-leaves-the-selection"), window: window)
        let segments = try XCTUnwrap(view.element(id: "tabs"))
        let frame = view.rect(of: segments)
        let point = CGPoint(x: frame.maxX - frame.width / 4, y: frame.midY)
        view.mouseDown(with: try pointerEvent(.leftMouseDown, in: view, at: point))
        XCTAssertTrue(try segmentInteraction(view).tracking)
        view.runtime.set("locked", .bool(true))
        view.updateNow()
        view.mouseUp(with: try pointerEvent(.leftMouseUp, in: view, at: point))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "tab"), .int(0))
    }

    func testAReleaseIsJudgedByTheValueThatTheDocumentHasThen() throws {
        let window = window()
        for (options, start, next, inside, picks, rests) in [
            ("", 1, 2, true, "1", 1), ("", 0, 1, true, "", 1), ("", 0, 2, false, "", 2), (", overlapping: true", 0, 2, true, "", 2),
        ] {
            let view = try makeView("""
            state tab = \(start)
            state picks = ""
            ZStack { Segments(titles: ["One", "Two", "Three"], selected: tab\(options)).onChange { picks = picks + "\\(newValue)"; tab = newValue }.id("tabs") }
            """, window: window)
            let segments = try XCTUnwrap(view.element(id: "tabs"))
            view.reducedMotion = true
            let tab = try segmentSelection(view).slots[1]
            let point = CGPoint(x: tab.midX, y: tab.midY)
            let outside = CGPoint(x: point.x, y: view.rect(of: segments).maxY + 30)
            view.mouseDown(with: try pointerEvent(.leftMouseDown, in: view, at: point))
            view.runtime.set("tab", .int(next))
            view.updateNow()
            view.mouseUp(with: try pointerEvent(.leftMouseUp, in: view, at: inside ? point : outside))
            view.updateNow()
            XCTAssertEqual(view.runtime.value(of: "picks"), .string(picks), "\(start) \(next)\(options)")
            XCTAssertEqual(view.runtime.value(of: "tab"), .int(rests), "\(start) \(next)\(options)")
            XCTAssertEqual(try XCTUnwrap(segmentSelection(view).frame).midX, try XCTUnwrap(segmentSelection(view).slots.dropFirst(rests).first).midX, accuracy: 0.5, "\(start) \(next)\(options)")
        }
    }

    func testUpAndDownArrowsMoveAFocusedVerticalSlider() throws {
        let window = window()
        let view = try makeView(Self.fixture("interaction-up-and-down-arrows-move-a-focused-vertical-slider"), window: window)
        view.routesKeys = true
        view.focus(try XCTUnwrap(view.element(id: "volume")))
        func press(_ key: String) {
            XCTAssertTrue(view.automationKey(key))
            view.updateNow()
        }
        press("up")
        XCTAssertEqual(view.runtime.value(of: "level"), .double(0.75))
        press("down")
        press("down")
        XCTAssertEqual(view.runtime.value(of: "level"), .double(0.25))
        view.runtime.set("waiting", .bool(true))
        view.updateNow()
        press("up")
        XCTAssertEqual(view.runtime.value(of: "level"), .double(0.25))
        XCTAssertEqual(view.runtime.value(of: "routed"), .int(0))
    }

    func testFocusedSliderStopsChangingWhenDisabled() throws {
        let window = window()
        let view = try makeView(volumeSlider, window: window)
        let slider = try XCTUnwrap(view.element(id: "volume"))
        view.focus(slider)
        XCTAssertTrue(view.automationKey("right"))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "volume")?.asDouble, 55)

        view.runtime.set("locked", .bool(true))
        view.updateNow()
        XCTAssertTrue(slider.style.disabled)
        XCTAssertTrue(view.automationKey("right"))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "volume")?.asDouble, 55)
    }

    func testDraggingSliderStopsChangingWhenDisabled() throws {
        let window = window()
        let view = try makeView(volumeSlider, window: window)
        let slider = try XCTUnwrap(view.element(id: "volume"))
        let frame = view.rect(of: slider)
        let start = CGPoint(x: frame.minX + frame.width / 4, y: frame.midY)
        let end = CGPoint(x: frame.maxX - frame.width / 4, y: frame.midY)
        view.mouseDown(with: try pointerEvent(.leftMouseDown, in: view, at: start))
        view.updateNow()
        let held = try XCTUnwrap(view.runtime.value(of: "volume")?.asDouble)
        XCTAssertLessThan(held, 50)

        view.runtime.set("locked", .bool(true))
        view.updateNow()
        XCTAssertTrue(slider.style.disabled)
        view.mouseDragged(with: try pointerEvent(.leftMouseDragged, in: view, at: end))
        view.mouseUp(with: try pointerEvent(.leftMouseUp, in: view, at: end))
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "volume")?.asDouble, held)
    }

    func testDisabledSliderFinishesAnActiveScrubWithoutSeeking() throws {
        let window = window()
        let view = try makeView(Self.fixture("interaction-disabled-slider-finishes-an-active-scrub-without-seeking"), window: window)
        var events: [String] = []
        view.onEmit = { [weak view] name, args in
            let event = args.first?.asString ?? name
            events.append(event)
            if event == "end" {
                XCTAssertEqual(args.last, .null)
                view?.runtime.set("locked", .bool(false))
                view?.updateNow()
            }
        }
        let slider = try XCTUnwrap(view.element(id: "bar"))
        let frame = view.rect(of: slider)
        let start = CGPoint(x: frame.minX + frame.width / 4, y: frame.midY)
        let end = CGPoint(x: frame.maxX - 8, y: frame.midY)
        view.mouseMoved(with: try pointerEvent(.mouseMoved, in: view, at: start))
        view.updateNow()
        XCTAssertEqual(events, ["hover"])
        view.mouseDown(with: try pointerEvent(.leftMouseDown, in: view, at: start))
        view.updateNow()
        XCTAssertEqual(events, ["hover", "start", "move"])
        XCTAssertEqual(try linearBarState(view, id: "bar").progress, 0.25, accuracy: 0.01)
        view.runtime.set("locked", .bool(true))
        view.updateNow()
        view.mouseDragged(with: try pointerEvent(.leftMouseDragged, in: view, at: end))
        view.mouseUp(with: try pointerEvent(.leftMouseUp, in: view, at: end))
        view.updateNow()
        XCTAssertEqual(events, ["hover", "start", "move", "end"])
        XCTAssertFalse(slider.style.disabled)
        XCTAssertEqual(try linearBarState(view, id: "bar").progress, 0.5, accuracy: 0.01)
    }

    func testSelectingTallLiveTextKeepsGlyphsAndSearchResults() throws {
        let window = window()
        let view = try makeView(Self.fixture("interaction-selecting-tall-live-text-keeps-glyphs-and-search-results"), window: window)
        let content = (1...245).map { "Section \($0). View details." }.joined(separator: "\n")
        view.runtime.set("content", .string(content))
        view.updateNow()
        let element = try XCTUnwrap(view.element(id: "body"))
        let layer = try XCTUnwrap(view.attachmentLayer(id: "body"))
        let path = Value.list(sequence(first: element, next: \.parent).reversed().flatMap { [Value.int(Int($0.node)), .int(0), .null] })
        let mark = [Value.string("markText"), path]
        XCTAssertGreaterThan(layer.bounds.height * layer.contentsScale, CGFloat(LoomRuntimeLimits.bitmapSide))
        let live = try XCTUnwrap(layer.sublayers?.first { $0 is LiveTextLayer } as? LiveTextLayer)
        let version = live.version
        try assertFind(view, ["Section": 245])

        XCTAssertNotNil(view.session.request(mark + [.list([.int(-4), .int(0), .int(0), .list([.int(0), .int(7)]), .null])]))
        view.updateNow()
        XCTAssertEqual(view.selectedPageText?.text, "Section")
        XCTAssertTrue(live.superlayer === layer)
        try assertFind(view, ["Section": 245])
        let fill = try XCTUnwrap(layer.sublayers?.first { $0 is CAShapeLayer } as? CAShapeLayer)
        let first = try XCTUnwrap(fill.path).boundingBox
        XCTAssertNotNil(view.session.request(mark + [.list([.int(-4), .int(0), .int(0), .list([.int(0), .int(32)]), .null])]))
        view.updateNow()
        XCTAssertGreaterThan(try XCTUnwrap(fill.path).boundingBox.height, first.height)
        XCTAssertEqual(live.version, version)
        layer.bounds.size.height = 4200
        layer.setNeedsLayout()
        let box = view.text.box(element, maxWidth: layer.bounds.width)
        let visible = box.origins.filter { $0.y < layer.bounds.maxY }.count
        try assertFind(view, ["Section": visible])
        XCTAssertGreaterThan(visible, 0)
        XCTAssertLessThan(visible, 245)
        XCTAssertNotNil(view.session.request(mark + [.list([.int(-4), .int(0), .int(0), .list([.int(0), .int(content.utf8.count)]), .null])]))
        view.updateNow()
        XCTAssertEqual(view.selectedPageText?.text, content)
        XCTAssertLessThanOrEqual(fill.frame.maxY, layer.bounds.maxY)
        XCTAssertGreaterThan(fill.frame.maxY, layer.bounds.maxY - 20)
        view.clearTextSelection(inID: "body")
        view.updateNow()
        XCTAssertNil(fill.superlayer)
        XCTAssertTrue(live.superlayer === layer)
        try assertFind(view, ["Section": visible])
    }

    func testChangedTextDropsItsSelection() throws {
        let window = window()
        let view = try makeView(Self.fixture("interaction-changed-text-drops-its-selection"), window: window)
        let element = try XCTUnwrap(view.element(id: "body"))
        let point = CGPoint(x: element.frame.minX + 5, y: element.frame.midY)
        send(.leftMouseDown, to: view, point, clicks: 2, at: 1)
        send(.leftMouseUp, to: view, point, clicks: 2, at: 1.1)
        XCTAssertEqual(view.selectedPageText?.text, "First")

        view.runtime.set("content", .string("Other answer"))
        view.updateNow()

        XCTAssertNil(view.selectedPageText?.text)
        XCTAssertNil(view.selectedPageText?.range)
    }

    func testSelectionSwitchesAtThePaddedBitmapLimit() throws {
        let window = window()
        let view = try makeView(#"state h = 20\#nText("Selection").font(size: 16).selectable().frame(height: h).id("body")"#, window: window)
        let element = try XCTUnwrap(view.element(id: "body"))
        let path = Value.list(sequence(first: element, next: \.parent).reversed().flatMap { [Value.int(Int($0.node)), .int(0), .null] })
        let limit = CGFloat(LoomRuntimeLimits.bitmapSide) / 2 - 2 * TextLayer.outset.height
        view.text.scale = 2
        set(view, "h", .double(limit))
        XCTAssertNotNil(view.session.request([.string("markText"), path, .int(0), .int(5), .int(0xff4477ff)]))
        view.updateNow()
        let layer = try XCTUnwrap(view.attachmentLayer(id: "body"))
        XCTAssertNotNil(layer.contents)
        set(view, "h", .double(limit + 0.5))
        let live = try XCTUnwrap(layer.sublayers?.first { $0 is LiveTextLayer })
        let fill = try XCTUnwrap(layer.sublayers?.first { $0 is CAShapeLayer } as? CAShapeLayer)
        XCTAssertTrue(layer.sublayers?.first === fill)
        XCTAssertNotNil(view.session.request([.string("markText"), path, .int(0), .int(5), .int(0xffff0000)]))
        view.updateNow()
        XCTAssertEqual(fill.fillColor, NSColor.red.cgColor)
        view.text.scale = 1
        view.renderAtNewScale()
        XCTAssertNil(fill.superlayer)
        XCTAssertNil(live.superlayer)
        XCTAssertNotNil(layer.contents)
        view.text.scale = 2
        view.renderAtNewScale()
        XCTAssertTrue(layer.contents != nil || layer.sublayers?.isEmpty == false)
        XCTAssertNotNil(layer.sublayers?.first { $0 is CAShapeLayer })
    }

    func testTextDragKeepsTheRasterWhileTheSelectedRangeStaysTheSame() throws {
        let window = window()
        let view = try makeView("Text(\"Sphinx of black quartz, judge my vow.\").font(size: 16).selectable().id(\"body\")", window: window)
        let element = try XCTUnwrap(view.element(id: "body"))
        let text = try XCTUnwrap(view.attachmentLayer(id: "body"))
        let frame = view.rect(of: element)
        let start = CGPoint(x: frame.minX + 4, y: frame.midY)
        let end = CGPoint(x: frame.minX + 45, y: frame.midY)

        view.mouseDown(with: try pointerEvent(.leftMouseDown, in: view, at: start))
        view.mouseDragged(with: try pointerEvent(.leftMouseDragged, in: view, at: end))
        let range = try XCTUnwrap(view.selectedPageText?.range)
        let generation = try XCTUnwrap(text.contents as AnyObject?)
        XCTAssertNotNil(text.contents)
        view.mouseDragged(with: try pointerEvent(.leftMouseDragged, in: view, at: end))
        XCTAssertEqual(view.selectedPageText?.range, range)
        XCTAssertTrue(text.contents as AnyObject? === generation)

        let path = Value.list(sequence(first: element, next: \.parent).reversed().flatMap { [Value.int(Int($0.node)), .int(0), .null] })
        XCTAssertNotNil(view.session.request([.string("markText"), path, .int(range.location), .int(NSMaxRange(range)), .int(0xffff0000)]))
        view.updateNow()
        let recolored = try XCTUnwrap(text.contents as AnyObject?)
        XCTAssertFalse(recolored === generation)
        view.mouseDragged(with: try pointerEvent(.leftMouseDragged, in: view, at: end))
        XCTAssertFalse(text.contents as AnyObject? === recolored)

        let next = CGPoint(x: end.x + 30, y: end.y)
        let extended = try XCTUnwrap(text.contents as AnyObject?)
        view.mouseDragged(with: try pointerEvent(.leftMouseDragged, in: view, at: next))
        XCTAssertNotEqual(view.selectedPageText?.range, range)
        XCTAssertFalse(text.contents as AnyObject? === extended)
        view.mouseUp(with: try pointerEvent(.leftMouseUp, in: view, at: next))
    }

    func testPointerFocusOptInPreservesAnEditorWithinTheRegion() throws {
        let window = window()
        let view = try makeView(Self.fixture("interaction-pointer-focus-opt-in-preserves-an-editor-within-the-region"), window: window)
        let container = NSView(frame: view.frame)
        window.contentView = container
        container.addSubview(view)
        let editor = NSTextView(frame: CGRect(x: 190, y: 260, width: 80, height: 80))
        editor.string = "selected text"
        container.addSubview(editor)
        let selection = NSRange(location: 0, length: 8)

        func click(_ point: CGPoint, modifiers: NSEvent.ModifierFlags = []) throws {
            view.mouseDown(with: try pointerEvent(.leftMouseDown, in: view, at: point, modifiers: modifiers))
            view.mouseUp(with: try pointerEvent(.leftMouseUp, in: view, at: point, modifiers: modifiers))
        }

        XCTAssertTrue(window.makeFirstResponder(editor))
        editor.setSelectedRange(selection)
        try click(CGPoint(x: 20, y: 15))
        XCTAssertTrue(window.firstResponder === view)
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))

        view.preservesPointerFocus = { $0.y < 40 }
        XCTAssertTrue(window.makeFirstResponder(editor))
        editor.setSelectedRange(selection)
        try click(CGPoint(x: 20, y: 15))
        try click(CGPoint(x: 95, y: 15))
        try click(CGPoint(x: 20, y: 15), modifiers: .control)
        XCTAssertTrue(window.firstResponder === editor)
        XCTAssertEqual(editor.selectedRange(), selection)
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(2))

        try click(CGPoint(x: 95, y: 60))
        XCTAssertTrue(window.firstResponder === view)
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(2))
    }

    func testWindowPointerFocusOptInPreservesTheEditorAndKeepsKeyboardFocus() throws {
        let app = NSApplication.shared
        let window = window()
        let view = try makeView(Self.fixture("interaction-window-pointer-focus-opt-in-preserves-the-editor-and-keeps-keyboard-focus"), window: window)
        let container = NSView(frame: view.frame)
        window.contentView = container
        container.addSubview(view)
        let editor = NSTextView(frame: CGRect(x: 190, y: 260, width: 80, height: 80))
        editor.string = "selected text"
        container.addSubview(editor)
        window.orderBack(nil)
        try XCTSkipIf(window.windowNumber <= 0, "WindowServer is unavailable")

        view.preservesPointerFocus = { [weak view] point in
            guard let view, let gift = view.element(id: "gift") else { return false }
            return view.rect(of: gift).contains(point)
        }
        func enqueue(_ event: NSEvent, mask: NSEvent.EventTypeMask) throws -> NSEvent {
            app.postEvent(event, atStart: true)
            return try XCTUnwrap(app.nextEvent(matching: mask, until: .distantPast, inMode: .default, dequeue: true))
        }
        func click(at point: CGPoint) throws {
            window.sendEvent(try enqueue(pointerEvent(.leftMouseDown, in: view, at: point), mask: .leftMouseDown))
            window.sendEvent(try enqueue(pointerEvent(.leftMouseUp, in: view, at: point), mask: .leftMouseUp))
        }

        XCTAssertTrue(window.makeFirstResponder(editor))
        let selection = NSRange(location: 0, length: 8)
        editor.setSelectedRange(selection)
        try click(at: CGPoint(x: 20, y: 15))
        XCTAssertTrue(window.firstResponder === editor)
        XCTAssertEqual(editor.selectedRange(), selection)
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))

        try click(at: CGPoint(x: 95, y: 60))
        XCTAssertTrue(window.firstResponder === view)
        XCTAssertTrue(window.makeFirstResponder(editor))
        let tab = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
            windowNumber: window.windowNumber, context: nil, characters: "\t", charactersIgnoringModifiers: "\t", isARepeat: false, keyCode: 48))
        let queuedTab = try enqueue(tab, mask: .keyDown)
        XCTAssertTrue(window.makeFirstResponder(view))
        view.keyDown(with: queuedTab)
        XCTAssertTrue(try XCTUnwrap(spokenElement(view, where: { $0.style.id == "gift" })).isAccessibilityFocused())
    }

    func testStationaryPressStillActivatesAndCanRestoreScaling() throws {
        let previous = LoomPlatformView.allowsPressScaling
        defer { LoomPlatformView.allowsPressScaling = previous }
        let window = window()
        let view = try makeView(Self.fixture("interaction-stationary-press-still-activates-and-can-restore-scaling"), window: window)
        let action = try XCTUnwrap(view.element(id: "action"))
        let playing = { view.attachmentLayers(id: "action").map { $0.animationKeys() ?? [] } }
        let point = CGPoint(x: view.rect(of: action).midX, y: view.rect(of: action).midY)
        var taps = 0
        view.onEmit = { name, _ in if name == "forward" { taps += 1 } }
        LoomPlatformView.allowsPressScaling = false
        view.updateNow()
        for _ in 0..<2 {
            view.mouseDown(with: try pointerEvent(.leftMouseDown, in: view, at: point))
            XCTAssertEqual(playing(), [[]])
            XCTAssertNil(view.layer?.animation(forKey: "loom.pressScale"))
            view.mouseUp(with: try pointerEvent(.leftMouseUp, in: view, at: point))
        }
        XCTAssertEqual(taps, 2)
        XCTAssertTrue(view.pressRow(action, on: true))
        XCTAssertEqual(playing(), [[]])
        XCTAssertTrue(view.pressRow(action, on: false))
        LoomPlatformView.allowsPressScaling = true
        XCTAssertTrue(view.pressRow(action, on: true))
        XCTAssertEqual(playing(), [["loom.pressScale"]])
        XCTAssertTrue(view.pressRow(action, on: false))
    }

    func testStandaloneButtonKeepsItsMorphSourcePressedThroughActivation() throws {
        let frame = CGRect(x: 0, y: 0, width: 31, height: 29)
        let window = NonRetinaWindow(frame: frame)
        defer { window.close() }
        let document = try LoomCompiler.compile(Self.fixture("interaction-standalone-button-keeps-its-morph-source-pressed-through-activation"))
        let view = openPage(document: document, context: LoomUIContext(theme: .light, localize: { $0 }), frame: frame, trust: .app, rendersInitially: false)
        window.contentView = view
        view.updateNow()

        let source = try XCTUnwrap(view.layer)
        let trigger = try XCTUnwrap(view.attachmentLayer(id: "trigger"))
        var pressedAtActivation = false
        view.onEmit = { name, _ in
            if name == "open" {
                pressedAtActivation = source.animation(forKey: "loom.pressScale")?.isRemovedOnCompletion == false
            }
        }

        let point = CGPoint(x: 15, y: 15)
        view.mouseDown(with: try pointerEvent(.leftMouseDown, in: view, at: point))
        XCTAssertNil(trigger.animation(forKey: "loom.pressScale"))
        let spring = try XCTUnwrap(source.animation(forKey: "loom.pressScale") as? CASpringAnimation)
        XCTAssertEqual(spring.keyPath, "transform")
        XCTAssertEqual(spring.duration / Double(spring.speed), 0.3, accuracy: 0.0001)

        let target = try XCTUnwrap(spring.toValue as? NSValue).caTransform3DValue
        let center = CGPoint(x: 15 - source.bounds.width * source.anchorPoint.x, y: 14 - source.bounds.height * source.anchorPoint.y)
        let transformed = center.applying(CATransform3DGetAffineTransform(target))
        XCTAssertEqual(target.m11, 1.03, accuracy: 0.0001)
        XCTAssertEqual(target.m22, 1.03, accuracy: 0.0001)
        XCTAssertEqual(transformed.x, center.x, accuracy: 0.0001)
        XCTAssertEqual(transformed.y, center.y, accuracy: 0.0001)

        view.mouseUp(with: try pointerEvent(.leftMouseUp, in: view, at: point))
        XCTAssertTrue(pressedAtActivation)
        let release = try XCTUnwrap(source.animation(forKey: "loom.pressScale") as? CASpringAnimation)
        XCTAssertTrue(release.isRemovedOnCompletion)
        let releasedTransform = try XCTUnwrap(release.toValue as? NSValue).caTransform3DValue
        XCTAssertTrue(CATransform3DIsIdentity(releasedTransform))
    }

    func testTopmostPressTargetOptInRejectsReleaseOverAnotherControl() throws {
        let window = window()
        let view = try makeView(Self.fixture("pointer-topmost-release"), window: window)
        let body = try XCTUnwrap(view.element(id: "body"))
        let outer = CGPoint(x: 89, y: 25)
        let inner = CGPoint(x: 91, y: 25)

        func release(from down: CGPoint, to up: CGPoint) throws {
            view.mouseDown(with: try pointerEvent(.leftMouseDown, in: view, at: down))
            view.mouseDragged(with: try pointerEvent(.leftMouseDragged, in: view, at: up))
            view.mouseUp(with: try pointerEvent(.leftMouseUp, in: view, at: up))
        }

        try release(from: outer, to: inner)
        XCTAssertEqual(view.runtime.value(of: "body"), .int(1))
        XCTAssertEqual(view.runtime.value(of: "child"), .int(0))

        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile(Self.fixture("pointer-topmost-release").replacingOccurrences(of: #".id("body")"#, with: #".windowPointerPress().id("body")"#)))
        view.runtime.set("body", .int(1))
        view.updateNow()
        try release(from: outer, to: inner)
        XCTAssertEqual(view.runtime.value(of: "body"), .int(1))
        XCTAssertEqual(view.runtime.value(of: "child"), .int(0))

        try release(from: outer, to: outer)
        try release(from: inner, to: inner)
        try release(from: inner, to: outer)
        XCTAssertEqual(view.runtime.value(of: "body"), .int(2))
        XCTAssertEqual(view.runtime.value(of: "child"), .int(1))
    }

    private final class PointerWindow: NSWindow {
        var cursor = CGPoint.zero
        override var mouseLocationOutsideOfEventStream: NSPoint { cursor }
    }

    func testWindowLongPressUsesHalfOpenNativeSlopAndCurrentTarget() throws {
        let frame = CGRect(x: 0, y: 0, width: 300, height: 400)
        let window = PointerWindow(frame: frame)
        defer { window.close() }
        let view = try makeView(Self.fixture("interaction-window-long-press-uses-half-open-native-slop-and-current-target"), window: window)
        let container = NSView(frame: frame)
        window.contentView = container
        container.addSubview(view)
        let center = CGPoint(x: 20, y: 15)
        let edge = CGPoint(x: 0.75, y: 15)
        let nestedEdge = CGPoint(x: 59.25, y: 15)

        let savedSchedule = LoomMacPageView.scheduleLongPressWork
        var pendingLongPress: DispatchWorkItem?
        LoomMacPageView.scheduleLongPressWork = { _, item in pendingLongPress = item }
        defer { LoomMacPageView.scheduleLongPressWork = savedSchedule }

        func hold(at point: CGPoint, actualDelta: CGPoint, deliverEvent: Bool,
                  coveredByNativeButton: Bool = false, coveringRelease: Bool = false, waitForDeadline: Bool = true,
                  moveWindow: Bool = false, releaseModifiers: NSEvent.ModifierFlags = [],
                  expectLongPress: Bool, expectTap: Bool? = nil) throws {
            let taps = view.runtime.value(of: "taps")?.asInt ?? 0
            let holds = view.runtime.value(of: "holds")?.asInt ?? 0
            pendingLongPress = nil
            let down = try pointerEvent(.leftMouseDown, in: view, at: point)
            window.cursor = down.locationInWindow
            view.mouseDown(with: down)
            window.cursor = CGPoint(x: down.locationInWindow.x + actualDelta.x, y: down.locationInWindow.y + actualDelta.y)
            if deliverEvent {
                let draggedPoint = view.convert(window.cursor, from: nil)
                view.mouseDragged(with: try pointerEvent(.leftMouseDragged, in: view, at: draggedPoint))
            }
            let button = coveredByNativeButton ? NSButton(frame: CGRect(origin: .zero, size: CGSize(width: 12, height: 12))) : nil
            if let button {
                let point = container.convert(window.cursor, from: nil)
                button.setFrameOrigin(CGPoint(x: point.x - 6, y: point.y - 6))
                container.addSubview(button)
                XCTAssertTrue(container.hitTest(container.convert(point, to: container.superview)) === button)
            }
            if waitForDeadline, let item = pendingLongPress, !item.isCancelled {
                item.perform()
            }
            let initialWindowOrigin = window.frame.origin
            if moveWindow {
                window.setFrameOrigin(CGPoint(x: initialWindowOrigin.x + 20, y: initialWindowOrigin.y))
            }
            if !coveringRelease { button?.removeFromSuperview() }
            window.cursor = down.locationInWindow
            view.mouseUp(with: try pointerEvent(.leftMouseUp, in: view, at: point, modifiers: releaseModifiers))
            button?.removeFromSuperview()
            if moveWindow { window.setFrameOrigin(initialWindowOrigin) }
            let shouldTap = expectTap ?? !expectLongPress
            XCTAssertEqual(view.runtime.value(of: "taps"), .int(taps + (shouldTap ? 1 : 0)))
            XCTAssertEqual(view.runtime.value(of: "holds"), .int(holds + (expectLongPress ? 1 : 0)))
        }

        try hold(at: center, actualDelta: CGPoint(x: -2, y: 0), deliverEvent: true, expectLongPress: true)
        let values = [view.value(of: "taps"), view.value(of: "holds")]
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile(Self.fixture("interaction-window-long-press-uses-half-open-native-slop-and-current-target").replacingOccurrences(of: #".id("target")"#, with: #".windowPointerPress().id("target")"#)))
        view.runtime.set("taps", values[0] ?? .int(0))
        view.runtime.set("holds", values[1] ?? .int(0))
        view.updateNow()
        try hold(at: center, actualDelta: .zero, deliverEvent: false, expectLongPress: true)
        try hold(at: center, actualDelta: CGPoint(x: 2, y: 0), deliverEvent: false, expectLongPress: true)
        try hold(at: center, actualDelta: CGPoint(x: -2, y: 0), deliverEvent: true, expectLongPress: false)
        try hold(at: center, actualDelta: CGPoint(x: 0, y: 2), deliverEvent: true, expectLongPress: true)
        try hold(at: center, actualDelta: CGPoint(x: 0, y: -2), deliverEvent: true, expectLongPress: false)
        try hold(at: center, actualDelta: CGPoint(x: 3, y: 0), deliverEvent: false, expectLongPress: false)
        try hold(at: edge, actualDelta: CGPoint(x: -1.5, y: 0), deliverEvent: true, expectLongPress: false)
        try hold(at: nestedEdge, actualDelta: CGPoint(x: 1.5, y: 0), deliverEvent: true, expectLongPress: false)
        try hold(at: center, actualDelta: .zero, deliverEvent: false, coveredByNativeButton: true, expectLongPress: false)
        try hold(at: center, actualDelta: .zero, deliverEvent: false, coveredByNativeButton: true,
                 coveringRelease: true, waitForDeadline: false, expectLongPress: false, expectTap: false)
        try hold(at: center, actualDelta: .zero, deliverEvent: false, coveredByNativeButton: true,
                 coveringRelease: true, expectLongPress: false, expectTap: false)
        try hold(at: center, actualDelta: .zero, deliverEvent: false, waitForDeadline: false, moveWindow: true,
                 expectLongPress: false, expectTap: false)
        try hold(at: center, actualDelta: .zero, deliverEvent: false, waitForDeadline: false, releaseModifiers: .control,
                 expectLongPress: false, expectTap: false)
    }

    func testWindowPointerPressModifierJudgesTheReleaseByTheWindowHitTest() throws {
        let frame = CGRect(x: 0, y: 0, width: 300, height: 400)
        let window = PointerWindow(frame: frame)
        defer { window.close() }
        let view = try makeView(Self.fixture("interaction-window-pointer-press-modifier-judges-the-release-by-the-window-hit-test"), window: window)
        let container = NSView(frame: frame)
        window.contentView = container
        container.addSubview(view)
        XCTAssertEqual(view.element(id: "judged")?.style.windowPointerPress, true)
        XCTAssertEqual(view.element(id: "plain")?.style.windowPointerPress, false)

        func click(_ point: CGPoint, covered: Bool) throws {
            let down = try pointerEvent(.leftMouseDown, in: view, at: point)
            window.cursor = down.locationInWindow
            view.mouseDown(with: down)
            let cover = covered ? NSButton(frame: CGRect(x: 0, y: 0, width: 12, height: 12)) : nil
            if let cover {
                let local = container.convert(window.cursor, from: nil)
                cover.setFrameOrigin(CGPoint(x: local.x - 6, y: local.y - 6))
                container.addSubview(cover)
            }
            view.mouseUp(with: try pointerEvent(.leftMouseUp, in: view, at: point))
            cover?.removeFromSuperview()
        }

        let judged = try XCTUnwrap(view.element(id: "judged"))
        let plain = try XCTUnwrap(view.element(id: "plain"))
        let judgedPoint = CGPoint(x: view.rect(of: judged).midX, y: view.rect(of: judged).midY)
        let plainPoint = CGPoint(x: view.rect(of: plain).midX, y: view.rect(of: plain).midY)
        try click(judgedPoint, covered: false)
        try click(plainPoint, covered: false)
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))
        XCTAssertEqual(view.runtime.value(of: "plainTaps"), .int(1))
        try click(judgedPoint, covered: true)
        try click(plainPoint, covered: true)
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))
        XCTAssertEqual(view.runtime.value(of: "plainTaps"), .int(2))
        window.cursor = .zero
        view.mouseDown(with: try pointerEvent(.leftMouseDown, in: view, at: judgedPoint))
        view.mouseUp(with: try pointerEvent(.leftMouseUp, in: view, at: judgedPoint))
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(2))
    }

    func testWindowLongPressRejectsInactiveTargetAndChangedWindow() throws {
        let frame = CGRect(x: 0, y: 0, width: 300, height: 400)
        let window = PointerWindow(frame: frame)
        let replacement = self.window()
        defer {
            window.close()
            replacement.close()
        }
        let view = try makeView(Self.fixture("interaction-window-long-press-rejects-inactive-target-and-changed-window").replacingOccurrences(of: #".id("target")"#, with: #".windowPointerPress().id("target")"#), window: window)
        let savedSchedule = LoomMacPageView.scheduleLongPressWork
        var pendingLongPress: DispatchWorkItem?
        LoomMacPageView.scheduleLongPressWork = { _, item in pendingLongPress = item }
        defer { LoomMacPageView.scheduleLongPressWork = savedSchedule }
        let point = CGPoint(x: 20, y: 15)

        let transitions: [() -> Void] = [
            {
                view.runtime.set("hidden", .bool(true))
                view.updateNow()
            },
            {
                view.runtime.set("disabled", .bool(true))
                view.updateNow()
            },
            { view.isHidden = true },
            { window.contentView = NSView(frame: frame) },
            { replacement.contentView = view },
        ]
        for transition in transitions {
            window.contentView = view
            view.isHidden = false
            view.runtime.set("hidden", .bool(false))
            view.runtime.set("disabled", .bool(false))
            view.updateNow()
            pendingLongPress = nil
            let down = try pointerEvent(.leftMouseDown, in: view, at: point)
            window.cursor = down.locationInWindow
            view.mouseDown(with: down)
            transition()
            if let item = pendingLongPress, !item.isCancelled { item.perform() }
            XCTAssertEqual(view.runtime.value(of: "holds"), .int(0))
        }
    }

    func testProxyTakesTheElementCornerRadiusOnlyWithMorphRadius() throws {
        let window = window()
        let view = try makeView(Self.fixture("interaction-proxy-takes-the-element-corner-radius-only-with-morph-radius"), window: window)
        XCTAssertEqual(try XCTUnwrap(view.interactionView(id: "glass")).layer?.cornerRadius, 18)
        XCTAssertEqual(try XCTUnwrap(view.interactionView(id: "rounded")).layer?.cornerRadius, 8)
        XCTAssertEqual(try XCTUnwrap(view.interactionView(id: "bare")).layer?.cornerRadius, 12.5)
        XCTAssertEqual(try XCTUnwrap(view.interactionView(id: "capped")).layer?.cornerRadius, 10)
        XCTAssertEqual(try XCTUnwrap(view.interactionView(id: "clipped")).layer?.cornerRadius, 6)
        XCTAssertEqual(try XCTUnwrap(view.interactionView(id: "square")).layer?.cornerRadius, 0)
    }

    func testProxyWithoutMorphRadiusKeepsTheClippedLayerRadius() throws {
        let window = window()
        let view = try makeView(Self.fixture("interaction-proxy-without-morph-radius-keeps-the-clipped-layer-radius"), window: window)
        XCTAssertEqual(["glass", "rounded", "clipped", "picture"].map { view.interactionView(id: $0)?.layer?.cornerRadius }, [0, 8, 6, 10])
    }

    func testProxySitsOverTheElementAndFollowsIt() throws {
        let window = window()
        let view = try makeView(source, window: window)
        let e = try XCTUnwrap(view.element(id: "thumb"))
        let proxy = try XCTUnwrap(view.interactionView(id: "thumb"))
        XCTAssertEqual(proxy.frame, view.rect(of: e))
        XCTAssertTrue(proxy.superview === view)
        XCTAssertNil(proxy.hitTest(NSPoint(x: proxy.frame.midX, y: proxy.frame.midY)))
        view.runtime.set("shift", .int(15))
        view.updateNow()
        XCTAssertTrue(view.interactionView(id: "thumb") === proxy, "one proxy per element")
        XCTAssertEqual(proxy.frame, view.rect(of: e))
        XCTAssertEqual(proxy.frame.minY, 35)
        XCTAssertNil(view.interactionView(id: "missing"))
        window.contentView = nil
        window.close()
    }

    func testModalMorphHoldsAndRestoresADrawnRowAfterItsLayoutChanges() throws {
        let reduceMotion = LoomModalMorph.reduceMotion
        LoomModalMorph.reduceMotion = { false }
        defer { LoomModalMorph.reduceMotion = reduceMotion }

        for offset in [30, 900] {
            let window = window()
            defer { window.close() }
            let view = try makeView(Self.fixture("interaction-modal-morph-holds-and-restores-a-drawn-row-after-its-layout-changes"), window: window)
            let parent = NSView(frame: view.frame)
            parent.wantsLayer = true
            window.contentView = parent
            parent.addSubview(view)
            view.updateNow()
            let source = { [weak view] in view?.interactionView(id: "row") }
            let hidden = { ["row", "neighbor"].map { view.attachmentLayers(id: $0).map(\.isHidden) } }
            XCTAssertEqual(hidden(), [[false, false], [false, false]])
            XCTAssertEqual(source()?.layer?.cornerRadius, 20)
            let initialFrame = try XCTUnwrap(source()?.frame)

            let release = LoomDocumentModal.hideSource(try XCTUnwrap(source()))
            XCTAssertEqual(hidden(), [[true, true], [false, false]])

            view.runtime.set("offset", .int(offset))
            view.runtime.set("title", .string("Updated balance"))
            view.updateNow()
            XCTAssertTrue(view.concealed["row"] != nil)

            let updatedRow = try XCTUnwrap(view.element(id: "row"))
            let updatedFrame = view.rect(of: updatedRow)
            XCTAssertNotEqual(updatedFrame, initialFrame)
            let remainsVisible = updatedFrame.intersects(view.bounds)
            XCTAssertEqual(remainsVisible, offset == 30)
            if remainsVisible {
                XCTAssertEqual(source()?.frame, updatedFrame)
                XCTAssertEqual(hidden()[0], [true, true])
            } else {
                XCTAssertNil(source())
                XCTAssertTrue(view.proxies["row"]?.superview === view)
            }

            if remainsVisible {
                let target = parent.convert(updatedFrame, from: view), modal = NSRect(x: 60, y: 140, width: 180, height: 120)
                let morph = try XCTUnwrap(LoomModalMorph.start(.init(opening: false, host: parent, liveContent: NSView(frame: modal), restore: { _ in }, borderWidth: 0,
                                                                     cornerRadius: 12, controlCornerRadius: 20, controlCorners: LoomModalMorph.allCorners,
                                                                     control: target, modal: modal, completion: {})))
                let morphLayer = try XCTUnwrap(parent.subviews.first { $0.layer?.animation(forKey: "modalMorph.position") != nil }?.layer)
                let position = morphLayer.animation(forKey: "modalMorph.position") as? CAKeyframeAnimation
                XCTAssertEqual((position?.values?.last as? NSValue)?.pointValue, NSPoint(
                    x: target.minX + target.width * morphLayer.anchorPoint.x,
                    y: target.minY + target.height * morphLayer.anchorPoint.y
                ))
                morph.cancel()
            }
            release()
            XCTAssertFalse(view.concealed["row"] != nil)

            view.runtime.set("offset", .int(0))
            view.updateNow()
            XCTAssertEqual(source()?.frame, initialFrame)
            XCTAssertEqual(hidden(), [[false, false], [false, false]])
        }
    }

    func testCopyIsASnapshotOfTheElementTopSideUp() throws {
        let window = window()
        let view = try makeView(source, window: window)
        let proxy = try XCTUnwrap(view.interactionView(id: "thumb"))
        let copy = try XCTUnwrap(proxy.copy() as? NSView)
        XCTAssertEqual(copy.frame.size, proxy.frame.size)
        let contents = try XCTUnwrap(copy.layer?.contents)
        XCTAssertEqual(CFGetTypeID(contents as CFTypeRef), CGImage.typeID)
        let image = contents as! CGImage
        let top = rgba(image, x: 4, y: 2)
        let bottom = rgba(image, x: 4, y: image.height - 3)
        XCTAssertGreaterThan(top[0], 200)
        XCTAssertLessThan(top[1], 120)
        XCTAssertGreaterThan(bottom[1], 120)
        XCTAssertLessThan(bottom[0], 120)
        window.contentView = nil
        window.close()
    }

    private let conditionalSource = try! InteractionTests.fixture("interaction-conditional-source")

    private func unmountTile(_ view: LoomMacPageView) {
        view.runtime.set("shown", .bool(false))
        view.updateNow()
    }

    func testProxyIsReusedWhileItsElementExists() throws {
        let window = window()
        let view = try makeView(conditionalSource, window: window)
        let proxy = try XCTUnwrap(view.interactionView(id: "tile"))
        let other = try XCTUnwrap(view.interactionView(id: "anchor"))
        view.runtime.set("shown", .bool(true))
        view.updateNow()
        XCTAssertTrue(view.interactionView(id: "tile") === proxy)
        XCTAssertTrue(view.interactionView(id: "anchor") === other)
        XCTAssertEqual(view.proxies.count, 2)
        XCTAssertTrue(proxy.superview === view)
    }

    func testProxyIsRemovedWhenItsMissingElementIsAskedFor() throws {
        let window = window()
        let view = try makeView(conditionalSource, window: window)
        let tile = try XCTUnwrap(view.interactionView(id: "tile"))
        let anchor = try XCTUnwrap(view.interactionView(id: "anchor"))
        unmountTile(view)
        XCTAssertNotNil(view.proxies["tile"], "nothing is pruned during a render")
        XCTAssertNil(view.interactionView(id: "tile"))
        XCTAssertNil(view.proxies["tile"])
        XCTAssertNil(tile.superview)
        XCTAssertTrue(view.proxies["anchor"] === anchor)
        XCTAssertTrue(anchor.superview === view)
    }

    func testStaleProxiesArePrunedWhenANewOneIsCreated() throws {
        let window = window()
        let view = try makeView(conditionalSource, window: window)
        let tile = try XCTUnwrap(view.interactionView(id: "tile") as? LoomInteractionView)
        let anchor = try XCTUnwrap(view.interactionView(id: "anchor"))
        unmountTile(view)
        XCTAssertTrue(view.proxies["tile"] === tile)
        _ = view.interactionView(id: "extra")
        XCTAssertEqual(Set(view.proxies.keys), ["anchor", "extra"])
        XCTAssertTrue(view.proxies["anchor"] === anchor)
        XCTAssertNil(tile.superview)
        XCTAssertNil(tile.host)
    }

    func testHeldProxyIsKeptUntilReleasedThenPrunedByTheNextCreation() throws {
        let window = window()
        let view = try makeView(conditionalSource, window: window)
        let tile = try XCTUnwrap(view.interactionView(id: "tile"))
        tile.isHidden = true
        unmountTile(view)
        _ = view.interactionView(id: "anchor")
        XCTAssertTrue(view.proxies["tile"] === tile)
        XCTAssertTrue(tile.superview === view)
        tile.isHidden = false
        _ = view.interactionView(id: "extra")
        XCTAssertNil(view.proxies["tile"])
        XCTAssertNil(tile.superview)
    }

    func testOpacityHeldProxySurvivesItsUnmount() throws {
        let window = window()
        let view = try makeView(conditionalSource, window: window)
        let tile = try XCTUnwrap(view.interactionView(id: "tile"))
        tile.layer?.opacity = 0
        unmountTile(view)
        _ = view.interactionView(id: "anchor")
        _ = view.interactionView(id: "extra")
        XCTAssertTrue(view.proxies["tile"] === tile)
        XCTAssertTrue(tile.superview === view)
        tile.layer?.opacity = 1
        _ = view.interactionView(id: "tile")
        XCTAssertNil(view.proxies["tile"])
    }

    func testCallerHoldingAPrunedProxyDoesNotCrash() throws {
        let window = window()
        let view = try makeView(conditionalSource, window: window)
        let proxy = try XCTUnwrap(view.interactionView(id: "tile") as? LoomInteractionView)
        unmountTile(view)
        XCTAssertNil(view.interactionView(id: "tile"))
        XCTAssertNil(view.proxies["tile"])
        XCTAssertNil(proxy.elementSnapshot)
        _ = proxy.copy()
        proxy.isHidden = true
        proxy.isHidden = false
        proxy.layer?.opacity = 0
        proxy.layer?.opacity = 1
        XCTAssertTrue(view.concealed.isEmpty, "an orphan never holds its former element")
        view.runtime.set("shown", .bool(true))
        view.updateNow()
        let fresh = try XCTUnwrap(view.interactionView(id: "tile"))
        XCTAssertFalse(fresh === proxy)
        XCTAssertTrue(fresh.superview === view)
    }

    func testProxyOfAnElementHiddenForATransitionSurvivesItsUnmount() throws {
        let window = window()
        let view = try makeView(conditionalSource, window: window)
        let proxy = try XCTUnwrap(view.interactionView(id: "tile"))
        view.setInteractionHidden(true, id: "tile")
        unmountTile(view)
        XCTAssertNil(view.interactionView(id: "tile"))
        _ = view.interactionView(id: "anchor")
        XCTAssertTrue(view.proxies["tile"] === proxy)
        XCTAssertTrue(proxy.superview === view)
        view.setInteractionHidden(false, id: "tile")
        XCTAssertNil(view.proxies["tile"])
    }

    func testProxyOfARetiredLazyRowIsReusedWhenTheRowIsRealisedAgain() throws {
        let window = window()
        let view = try makeView("""
        state rows = map(range(200), i => ["id": i + 1])
        ScrollView {
            List { for r in rows key r.id { Text("Row \\(r.id)").frame(height: 30).fillWidth().id("r-\\(r.id)") } }
        }.id("s")
        """, window: window)
        let scroll = try XCTUnwrap(view.element(id: "s"))
        let proxy = try XCTUnwrap(view.interactionView(id: "r-1"))
        view.scroll(scroll, toOffset: 150 * 30, animated: false)
        view.updateNow()
        XCTAssertNotNil(view.element(id: "r-151"))
        let deadline = Date().addingTimeInterval(5)
        while view.element(id: "r-1") != nil, Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.01))
        }
        XCTAssertNil(view.element(id: "r-1"))
        XCTAssertTrue(view.proxies["r-1"] === proxy, "nothing is pruned while rows retire")
        view.scroll(scroll, toOffset: 0, animated: false)
        view.updateNow()
        XCTAssertTrue(view.interactionView(id: "r-1") === proxy)
        XCTAssertTrue(proxy.superview === view)
    }

    func testCopyOfLayerlessStackKeepsSquareCorners() throws {
        let window = window()
        let view = try makeView(Self.fixture("interaction-copy-of-layerless-stack-keeps-square-corners"), window: window)
        let element = try XCTUnwrap(view.element(id: "thumb"))
        XCTAssertEqual(element.style.cornerRadius, 12)
        XCTAssertNil(element.renderObject)
        let proxy = try XCTUnwrap(view.interactionView(id: "thumb"))
        let copy = try XCTUnwrap(proxy.copy() as? NSView)
        let layer = try XCTUnwrap(copy.layer)
        XCTAssertNotNil(layer.contents)
        XCTAssertEqual(layer.cornerRadius, 0)
    }

    func testHiddenElementStaysHiddenAcrossUpdatesUntilShown() throws {
        let window = window()
        let images = FakeImageSource()
        let view = try makeView(Self.fixture("interaction-hidden-element-stays-hidden-across-updates-until-shown"), window: window, images: images)
        let layer = try XCTUnwrap(view.attachmentLayer(id: "thumb"))
        view.setInteractionHidden(true, id: "thumb")
        XCTAssertTrue(layer.isHidden)
        let proxy = try XCTUnwrap(view.interactionView(id: "thumb") as? LoomInteractionView)
        XCTAssertTrue(proxy.elementSnapshot === FakeImageSource.image("peer:7"), "an image element snapshots as its own contents")
        view.runtime.set("shift", .int(5))
        view.updateNow()
        XCTAssertTrue((view.attachmentLayer(id: "thumb"))?.isHidden == true)
        XCTAssertEqual(view.interactionView(id: "thumb")?.frame, view.rect(of: try XCTUnwrap(view.element(id: "thumb"))))
        view.setInteractionHidden(false, id: "thumb")
        XCTAssertFalse((view.attachmentLayer(id: "thumb"))?.isHidden ?? true)
        XCTAssertTrue(view.proxies.isEmpty)
        window.contentView = nil
        window.close()
    }

    func testShiftClickAtTheEndOfSelectableTextIncludesTheLastLetter() throws {
        let view = try openPage(Self.fixture("interaction-shift-click-at-the-end-of-selectable-text-includes-the-last-letter"), width: 300, height: 40)
        view.updateNow()
        let element = try XCTUnwrap(view.element(id: "body"))
        let box = try XCTUnwrap(view.text.box(element, maxWidth: element.frame.width))
        let frame = view.rect(of: element)
        let end = CGPoint(x: frame.minX + box.origins[0].x + CTLineGetOffsetForStringIndex(box.lines[0], 17, nil) - 1, y: frame.midY)
        func mouse(_ type: NSEvent.EventType) throws -> NSEvent {
            try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(end, to: nil), modifierFlags: .shift, timestamp: 0,
                                             windowNumber: 0, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        }
        let start = CGPoint(x: frame.minX + 4, y: frame.midY)
        send(.leftMouseDown, to: view, start, clicks: 2, at: 1)
        send(.leftMouseUp, to: view, start, clicks: 2, at: 1.1)
        XCTAssertEqual(view.selectedPageText?.range, NSRange(location: 0, length: 5))
        view.mouseDown(with: try mouse(.leftMouseDown))
        view.mouseUp(with: try mouse(.leftMouseUp))
        XCTAssertEqual(view.selectedPageText?.text, "alpha bravo gamma")
    }
}

private final class NonRetinaWindow: NSWindow {
    override var backingScaleFactor: CGFloat { 1 }
}
