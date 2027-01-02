import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class TimePickerTests: XCTestCase {
    func make(_ time: String = "[\"hours\": 9, \"minutes\": 5, \"seconds\": nil]", label: String = "", keep: Bool = true) throws -> (NSWindow, LoomMacPageView) {
        let accessibility = label.isEmpty ? "" : ".accessibility(\"\(label)\")"
        let doc = try LoomCompiler.compile("""
        state time = \(time)
        state locked = false
        state seen = nil
        state changes = 0
        VStack(spacing: 0, alignment: .leading) { Text("Opening").id("label"); TimePicker(time: time).frame(width: 120, height: 30).glass(radius: 16).id("t").disabled(locked)\(accessibility).onChange { \(keep ? "time = newValue; " : "")seen = newValue; changes = changes + 1 }; Spacer() }.padding(20)
        """)
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 100))
        let view = openPage(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 300, height: 100), trust: .app)
        window.contentView = view
        view.updateNow()
        return (window, view)
    }

    func picker(_ view: LoomMacPageView) throws -> LoomAccessibilityElement {
        view.updateNow()
        return try XCTUnwrap(view.accessibilityChildrenThroughScrollAreas().compactMap { $0 as? LoomAccessibilityElement }.first { $0.accessibilityRole() == .group })
    }

    func key(_ code: UInt16, _ picker: LoomMacPageView, modifiers: NSEvent.ModifierFlags = []) {
        let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: modifiers, timestamp: 0, windowNumber: picker.window?.windowNumber ?? 0, context: nil, characters: "", charactersIgnoringModifiers: "", isARepeat: false, keyCode: code)!
        picker.keyDown(with: event)
    }

    func digit(_ d: Int, _ picker: LoomMacPageView) {
        key([29, 18, 19, 20, 21, 23, 22, 26, 28, 25][d], picker)
    }

    func textWidth(_ text: String) -> CGFloat {
        ceil(LoomTypesetter.lineWidth(LoomCoreTextBackend.line(text, font: .systemFont(ofSize: 13))))
    }

    func fills(_ view: LoomMacPageView) -> [CALayer] {
        func pieces(_ layer: CALayer) -> [CALayer] { [layer] + (layer.sublayers ?? []).flatMap(pieces) }
        view.updateNow()
        return (Optional(view.content)).map(pieces)?.filter { $0.cornerRadius == 4 && $0.backgroundColor != nil } ?? []
    }

    func windowPoint(_ p: LoomAccessibilityElement, _ point: CGPoint, _ view: LoomMacPageView) -> CGPoint {
        view.window!.convertPoint(fromScreen: CGPoint(x: p.accessibilityFrame().minX + point.x, y: p.accessibilityFrame().maxY - point.y))
    }

    func time(_ h: Int, _ m: Int, _ s: Int? = nil) -> Value {
        .record(["hours": .int(h), "minutes": .int(m), "seconds": s.map { .int($0) } ?? .null])
    }

    func testMidnightHasTheSameDigitsAndFieldFramesOnFirstAndLaterDrawsAt1x() throws {
        final class Window: NSWindow {
            override var backingScaleFactor: CGFloat { 1 }
        }
        let doc = try LoomCompiler.compile("""
        state time = ["hours": 0, "minutes": 0, "seconds": nil]
        TimePicker(time: time).frame(width: 120, height: 30).id("t")
        """)
        let frame = NSRect(x: 0, y: 0, width: 120, height: 30)
        let view = openPage(document: doc, theme: .light, frame: frame, trust: .app, rendersInitially: false)
        let window = Window(view)
        defer { window.close() }
        _ = view.prepareScale(.init(percent: 100, backing: 1))
        view.updateNow()
        let p = try picker(view)
        view.layoutSubtreeIfNeeded()
        XCTAssertEqual(try XCTUnwrap(view.attachmentLayer(id: "t")).contentsScale, 1)
        XCTAssertEqual(p.accessibilityValue() as? String, "00:00")
        let first = try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement]).map { $0.accessibilityFrame().offsetBy(dx: -p.accessibilityFrame().minX, dy: -p.accessibilityFrame().minY) }
        view.runtime.set("time", time(9, 5))
        view.updateNow()
        view.runtime.set("time", time(0, 0))
        view.updateNow()
        XCTAssertEqual(try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement]).map { $0.accessibilityFrame().offsetBy(dx: -p.accessibilityFrame().minX, dy: -p.accessibilityFrame().minY) }, first)
        XCTAssertEqual(view.frameClock.subscriberCount, 0)
    }

    func testIsALayerFieldInputWithTwoFieldsAndTheLegacyLayout() throws {
        let (w, view) = try make()
        let p = try picker(view)
        XCTAssertEqual(view.element(id: "t")?.kind, .timePicker)
        XCTAssertTrue(view.subviews.isEmpty)
        XCTAssertEqual(p.accessibilityFrame().size, CGSize(width: 120, height: 30))
        let fields = try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement]).map { $0.accessibilityFrame().offsetBy(dx: -p.accessibilityFrame().minX, dy: -p.accessibilityFrame().minY) }
        XCTAssertEqual(fields.count, 2)
        XCTAssertEqual(p.accessibilityValue() as? String, "09:05")
        let minutes = fields[1]
        XCTAssertEqual(minutes.maxX, 120 - 30)
        XCTAssertEqual(minutes.minY, ((30 - minutes.height) / 2).rounded())
        XCTAssertEqual(fields[0].width, textWidth("09") + 6)
        XCTAssertTrue(view.hasTextInput)
        XCTAssertTrue(view.firstTextInputResponder() === view)
        w.close()
    }

    func testSecondsAddAThirdFieldAndCentreTheMinutes() throws {
        let (w, view) = try make("[\"hours\": 1, \"minutes\": 2, \"seconds\": 3]")
        let p = try picker(view)
        let fields = try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement]).map { $0.accessibilityFrame().offsetBy(dx: -p.accessibilityFrame().minX, dy: -p.accessibilityFrame().minY) }
        XCTAssertEqual(p.accessibilityValue() as? String, "01:02:03")
        XCTAssertEqual(fields[1].minX, ((120 - fields[1].width) / 2).rounded())
        XCTAssertEqual(fields[2].minX, fields[1].maxX + textWidth(":") + 5)
        XCTAssertEqual(fields[0].minX, fields[1].minX - fields[0].width - textWidth(":") - 5)
        w.close()
    }

    func testFocusFillsTheFieldWithAccentAndEscapeResigns() throws {
        let (w, view) = try make()
        let p = try picker(view)
        XCTAssertTrue(fills(view).isEmpty)
        XCTAssertTrue(view.focusField(id: "t"))
        XCTAssertTrue(w.firstResponder === view && view.isEditable)
        XCTAssertTrue(view.isEditable)
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 0)
        XCTAssertEqual(fills(view).map(\.backgroundColor), [LoomTheme.light.color(nil, default: "accent")])
        let hours = try XCTUnwrap((p.accessibilityChildren() as? [LoomAccessibilityElement])?[0].rustItem?.frame)
        XCTAssertEqual(fills(view).map { $0.convert($0.bounds, to: view.content) }, [hours])
        key(48, view)
        XCTAssertEqual(fills(view).map { $0.convert($0.bounds, to: view.content) }, [try XCTUnwrap((p.accessibilityChildren() as? [LoomAccessibilityElement])?[1].rustItem?.frame)])
        key(53, view)
        XCTAssertFalse(w.firstResponder === view && view.isEditable)
        XCTAssertFalse(view.isEditable)
        XCTAssertTrue(fills(view).isEmpty)
        w.close()
    }

    func testEscapeGivesTheKeyboardBackToTheView() throws {
        let (w, view) = try make()
        XCTAssertTrue(view.focusField(id: "t"))
        XCTAssertTrue(w.firstResponder === view && view.isEditable)
        key(53, view)
        XCTAssertTrue(w.firstResponder === view)
        XCTAssertNil(view.focusedFieldId)
        w.close()
    }

    func testTabRightAndLeftCycleTheFields() throws {
        let (w, view) = try make("[\"hours\": 1, \"minutes\": 2, \"seconds\": 3]")
        let p = try picker(view)
        XCTAssertTrue(view.focusField(id: "t"))
        key(48, view)
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 1)
        key(124, view)
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 2)
        key(48, view)
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 0)
        key(123, view)
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 2)
        key(123, view)
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 1)
        digit(4, view)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "seen"), time(1, 4, 3))
        let shiftTab = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [.shift], timestamp: 0, windowNumber: w.windowNumber, context: nil, characters: "\t", charactersIgnoringModifiers: "\t", isARepeat: false, keyCode: 48)!
        view.keyDown(with: shiftTab)
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 0)
        view.keyDown(with: shiftTab)
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 2)
        view.keyDown(with: shiftTab)
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 1)
        w.close()
    }

    func testShiftTabMovesToThePreviousField() throws {
        let (w, view) = try make("[\"hours\": 9, \"minutes\": 5, \"seconds\": 7]")
        defer { w.close() }
        let p = try picker(view)
        XCTAssertTrue(view.focusField(id: "t"))
        key(123, view)
        for expected in [1, 0, 2] {
            key(48, view, modifiers: .shift)
            XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, expected)
        }
    }

    func testWithoutSecondsLeftFromHoursAndRightFromMinutesWrap() throws {
        let (w, view) = try make()
        let p = try picker(view)
        XCTAssertTrue(view.focusField(id: "t"))
        key(123, view)
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 1)
        key(124, view)
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 0)
        w.close()
    }

    func testAClickFocusesTheFieldUnderThePointer() throws {
        let (w, view) = try make()
        let p = try picker(view)
        let minutes = try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement]).map { $0.accessibilityFrame().offsetBy(dx: -p.accessibilityFrame().minX, dy: -p.accessibilityFrame().minY) }[1]
        let point = windowPoint(p, CGPoint(x: minutes.midX, y: minutes.midY), view)
        let event = NSEvent.mouseEvent(with: .leftMouseDown, location: point, modifierFlags: [], timestamp: 0, windowNumber: w.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
        XCTAssertTrue(view.acceptsFirstMouse(for: event))
        view.mouseDown(with: event)
        XCTAssertTrue(w.firstResponder === view && view.isEditable)
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 1)
        digit(8, view)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "seen"), time(9, 8))
        w.close()
    }

    func testDigitsAppendOnlyToTheUsersOwnEntry() throws {
        let (window, view) = try make()
        defer { window.close() }
        let p = try picker(view)
        XCTAssertTrue(view.focusField(id: "t"))
        digit(2, view)
        view.updateNow()
        view.runtime.set("time", time(7, 30))
        view.updateNow()
        digit(1, view)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "seen"), time(1, 30))
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 0)
        view.runtime.set("time", time(1, 45))
        view.updateNow()
        digit(6, view)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "seen"), time(16, 45))
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 1)
    }

    func testRemovingSecondsStartsFreshInMinutes() throws {
        let (window, view) = try make("[\"hours\": 9, \"minutes\": 5, \"seconds\": 0]")
        defer { window.close() }
        let p = try picker(view)
        XCTAssertTrue(view.focusField(id: "t"))
        key(123, view)
        digit(2, view)
        view.updateNow()
        view.runtime.set("time", time(9, 5))
        view.updateNow()
        digit(3, view)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "seen"), time(9, 3))
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 1)
    }

    func testOnlyTypedDigitsCanStartAPair() throws {
        let (window, view) = try make()
        defer { window.close() }
        let p = try picker(view)
        XCTAssertTrue(view.focusField(id: "t"))
        key(51, view)
        digit(1, view)
        view.updateNow()
        XCTAssertEqual(p.accessibilityValue() as? String, "01:05")
        XCTAssertTrue((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement]))[0].accessibilityPerformIncrement())
        view.updateNow()
        digit(3, view)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "seen"), time(3, 5))
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 0)
    }

    func testThePickerAlwaysShowsTheScreensTime() throws {
        let (w, view) = try make(keep: false)
        let p = try picker(view)
        view.runtime.set("time", time(18, 45, 30))
        view.updateNow()
        XCTAssertEqual(p.accessibilityValue() as? String, "18:45:30")
        XCTAssertTrue(view.focusField(id: "t"))
        digit(2, view)
        XCTAssertEqual(p.accessibilityValue() as? String, "02:45:30")
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "seen"), time(2, 45, 30))
        XCTAssertEqual(view.runtime.value(of: "time"), time(18, 45, 30))
        XCTAssertEqual(p.accessibilityValue() as? String, "18:45:30")
        w.close()
    }

    func testKeypadDigitsAndSecondsAppend() throws {
        let (w, view) = try make("[\"hours\": 1, \"minutes\": 2, \"seconds\": 3]")
        let p = try picker(view)
        XCTAssertTrue(view.focusField(id: "t"))
        key(48, view)
        key(48, view)
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 2)
        key(87, view)
        key(92, view)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "seen"), time(1, 2, 59))
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 0)
        key(82, view)
        key(91, view)
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "seen"), time(8, 2, 59))
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 1)
        w.close()
    }

    func testClicksOutsideTheFieldsDontFocus() throws {
        let (w, view) = try make()
        w.setFrameOrigin(NSPoint(x: -10000, y: -10000))
        w.orderFrontRegardless()
        let p = try picker(view)
        let fields = try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement]).map { $0.accessibilityFrame().offsetBy(dx: -p.accessibilityFrame().minX, dy: -p.accessibilityFrame().minY) }
        click(windowPoint(p, CGPoint(x: 4, y: 15), view), w)
        XCTAssertFalse(w.firstResponder === view && view.isEditable)
        let label = try XCTUnwrap(view.element(id: "label"))
        let labelFrame = view.absoluteFrame(label)
        click(view.convert(CGPoint(x: labelFrame.midX, y: labelFrame.midY), to: nil), w)
        XCTAssertFalse(w.firstResponder === view && view.isEditable)
        click(windowPoint(p, CGPoint(x: fields[1].midX, y: fields[1].midY), view), w)
        XCTAssertTrue(w.firstResponder === view && view.isEditable)
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 1)
        click(windowPoint(p, CGPoint(x: (fields[0].maxX + fields[1].minX) / 2, y: 15), view), w)
        XCTAssertTrue(w.firstResponder === view && view.isEditable)
        XCTAssertEqual((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true }, 1)
        w.close()
    }

    func testVoiceOverGroupWithWrappingIncrementors() throws {
        let (w, view) = try make("[\"hours\": 23, \"minutes\": 0, \"seconds\": nil]")
        let p = try picker(view)
        XCTAssertTrue(view.accessibilityChildren()?.contains { $0 as AnyObject === p } ?? false)
        XCTAssertEqual(p.accessibilityRole(), .group)
        XCTAssertEqual(p.accessibilityLabel(), "Time")
        XCTAssertEqual(p.accessibilityValue() as? String, "23:00")
        let fields = (p.accessibilityChildren() ?? []).compactMap { $0 as? NSAccessibilityElement }
        XCTAssertEqual(fields.map { $0.accessibilityLabel() }, ["Hours", "Minutes"])
        XCTAssertTrue(fields.allSatisfy { $0.accessibilityRole() == .incrementor })
        XCTAssertTrue(fields.allSatisfy { view.accessibilityHitTest(NSPoint(x: $0.accessibilityFrame().midX, y: $0.accessibilityFrame().midY)) as AnyObject === $0 })
        XCTAssertTrue(fields[0].accessibilityPerformIncrement())
        XCTAssertTrue(fields[1].accessibilityPerformDecrement())
        view.updateNow()
        XCTAssertEqual(view.runtime.value(of: "seen"), time(0, 59))
        XCTAssertEqual(p.accessibilityValue() as? String, "00:59")
        XCTAssertEqual(fields.map { $0.accessibilityValue() as? String }, ["0", "59"])
        w.close()

        let (w2, labelled) = try make(label: "Opening Time")
        XCTAssertEqual(try picker(labelled).accessibilityLabel(), "Opening Time")
        w2.close()
    }

    func testTheHostPassesTabAndArrowsToTheFocusedFieldOnly() throws {
        let (w, view) = try make()
        XCTAssertTrue(view.runtime.document.has(.timePicker))
        XCTAssertFalse(view.keyFieldTakes(48))
        XCTAssertTrue(view.focusField(id: "t"))
        XCTAssertEqual([48, 123, 124, 36, 53, 18, 125].map { view.keyFieldTakes($0) }, [true, true, true, false, false, false, false])
        w.makeFirstResponder(nil)
        XCTAssertFalse(view.keyFieldTakes(48))
        w.close()
    }

    func testShakeMovesThePickerLayerAsTheLegacyShake() throws {
        let (w, view) = try make()
        view.shake(id: "t", silent: true)
        let shake = try XCTUnwrap(view.attachmentLayer(id: "t")?.animation(forKey: "position") as? CABasicAnimation)
        XCTAssertEqual(shake.duration, 0.04)
        XCTAssertEqual(shake.repeatCount, 4)
        XCTAssertTrue(shake.autoreverses)
        w.close()
    }

    func testFocusedPickerBecomingAPassivePreviewRejectsKeysAndVoiceOver() throws {
        let (window, view) = try make()
        let field = try picker(view)
        XCTAssertTrue(view.focusField(id: "t"))
        let preview = TestSheet(view, try LoomCompiler.compile(#"state modal = nil Media("modal:content").fillWidth().fillHeight().id("modal.content")"#), ["animated": false, "focus": .null, "keys": false])
        window.contentView = NSView(frame: view.frame)
        preview.open(in: window)
        defer { preview.close(); window.close() }
        let before = field.accessibilityValue() as? String
        digit(1, view)
        XCTAssertFalse((try XCTUnwrap(field.accessibilityChildren() as? [LoomAccessibilityElement]))[0].accessibilityPerformIncrement())
        XCTAssertEqual(field.accessibilityValue() as? String, before)
    }

    func testDisablingTheTimePickerEndsEditingAndBlocksNativeActions() throws {
        let (window, view) = try make()
        defer { window.close() }
        let picker = try picker(view)
        let hour = try XCTUnwrap(picker.accessibilityChildren()?.first as? LoomAccessibilityElement)
        XCTAssertTrue(view.focusField(id: "t"))
        XCTAssertTrue(window.firstResponder === view && view.isEditable)
        XCTAssertTrue(hour.accessibilityPerformIncrement())
        view.updateNow()
        XCTAssertEqual(picker.accessibilityValue() as? String, "10:05")
        XCTAssertEqual(view.runtime.value(of: "changes"), .int(1))

        view.runtime.set("locked", .bool(true))
        view.updateNow()
        XCTAssertFalse(window.firstResponder === view && view.isEditable)
        XCTAssertFalse(hour.isAccessibilityEnabled())
        XCTAssertFalse(hour.accessibilityPerformIncrement())
        XCTAssertFalse(hour.accessibilityPerformDecrement())
        hour.setAccessibilityFocused(true)
        digit(5, view)
        let hoursFrame = hour.accessibilityFrame()
        let point = window.convertPoint(fromScreen: CGPoint(x: hoursFrame.midX, y: hoursFrame.midY))
        let event = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: point, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
        view.mouseDown(with: event)
        view.updateNow()
        XCTAssertFalse(window.firstResponder === view && view.isEditable)
        XCTAssertEqual(picker.accessibilityValue() as? String, "10:05")
        XCTAssertEqual(view.runtime.value(of: "changes"), .int(1))

        view.runtime.set("locked", .bool(false))
        view.updateNow()
        view.mouseDown(with: event)
        XCTAssertTrue(window.firstResponder === view && view.isEditable)
        digit(5, view)
        view.updateNow()
        XCTAssertEqual(picker.accessibilityValue() as? String, "05:05")
        XCTAssertEqual(view.runtime.value(of: "changes"), .int(2))
    }

    func testRemovedSecondsDoNotControlAReplacementField() throws {
        let (window, view) = try make("[\"hours\": 1, \"minutes\": 2, \"seconds\": 3]")
        defer { window.close() }
        let layer = try picker(view)
        let fields = (try XCTUnwrap(layer.accessibilityChildren() as? [LoomAccessibilityElement]))
        let seconds = try XCTUnwrap(fields.last)
        view.runtime.set("time", time(1, 2))
        view.updateNow()
        XCTAssertFalse(seconds.isAccessibilityEnabled())
        view.runtime.set("time", time(1, 2, 4))
        view.updateNow()
        XCTAssertFalse(seconds.accessibilityPerformIncrement())
        XCTAssertIdentical(fields.first, (try XCTUnwrap(layer.accessibilityChildren() as? [LoomAccessibilityElement])).first)
        let current = try XCTUnwrap((try XCTUnwrap(layer.accessibilityChildren() as? [LoomAccessibilityElement])).last)
        XCTAssertTrue(current.accessibilityPerformIncrement())
        XCTAssertEqual(layer.accessibilityValue() as? String, "01:02:05")
    }

    func testReusedPickerRejectsInputFromItsPreviousOwner() throws {
        let doc = try LoomCompiler.compile("""
        state step = 0
        state opening = ["hours": 8, "minutes": 20]
        state closing = ["hours": 17, "minutes": 45]
        VStack {
            if step == 0 { TimePicker(time: opening).id("t").onChange { opening = newValue } }
            if step == 2 { TimePicker(time: closing).id("end").onChange { closing = newValue } }
        }
        """)
        let frame = NSRect(x: 0, y: 0, width: 300, height: 100)
        let window = makeWindow(frame: frame)
        defer { window.close() }
        let view = openPage(document: doc, frame: frame)
        window.contentView = view
        view.updateNow()
        let group = try picker(view)
        let input = try XCTUnwrap(view.textInputResponder(id: "t"))
        let hour = try XCTUnwrap(group.accessibilityChildren()?.first as? LoomAccessibilityElement)
        XCTAssertTrue(view.focusField(id: "t"))

        view.runtime.set("step", .int(1))
        view.updateNow()
        XCTAssertFalse(view.isEditable)
        XCTAssertFalse(hour.isAccessibilityEnabled())
        XCTAssertNil(group.accessibilityChildren())

        view.runtime.set("step", .int(2))
        view.updateNow()
        let replacement = try picker(view)
        XCTAssertNotIdentical(replacement, group)
        window.makeFirstResponder(input)
        XCTAssertFalse(view.isEditable)
        XCTAssertFalse(hour.accessibilityPerformIncrement())
        hour.setAccessibilityFocused(true)
        XCTAssertFalse(view.isEditable)
        XCTAssertNil(group.accessibilityValue())
        view.updateNow()
        XCTAssertEqual(replacement.accessibilityValue() as? String, "17:45")

        XCTAssertTrue(view.focusField(id: "end"))
        let current = try XCTUnwrap(replacement.accessibilityChildren()?.first as? LoomAccessibilityElement)
        XCTAssertTrue(current.accessibilityPerformIncrement())
        view.updateNow()
        XCTAssertEqual(replacement.accessibilityValue() as? String, "18:45")
    }

    func testLeavingTheWindowOrBeingRemovedDropsTheFocusedField() throws {
        let (w, view) = try make()
        let p = try picker(view)
        XCTAssertTrue(view.focusField(id: "t"))
        XCTAssertTrue(w.firstResponder === view && view.isEditable)
        w.contentView = nil
        XCTAssertFalse(w.firstResponder === view && view.isEditable)
        XCTAssertNil((try XCTUnwrap(p.accessibilityChildren() as? [LoomAccessibilityElement])).firstIndex { $0.rustItem?.focused == true })
        w.close()

        let doc = try LoomCompiler.compile("""
        state shown = true
        state time = ["hours": 9, "minutes": 5]
        VStack { if shown { TimePicker(time: time).frame(width: 120, height: 30).id("t") } }
        """)
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 100))
        defer { window.close() }
        let shown = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 100))
        window.contentView = shown
        shown.updateNow()
        XCTAssertTrue(shown.focusField(id: "t"))
        XCTAssertTrue(window.firstResponder === shown && shown.isEditable)
        shown.runtime.set("shown", .bool(false))
        shown.updateNow()
        XCTAssertFalse(window.firstResponder === shown && shown.isEditable)
    }
}
