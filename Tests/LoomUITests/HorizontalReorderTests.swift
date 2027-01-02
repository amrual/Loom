import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class HorizontalReorderTests: LoomUITestCase {
    private var events: [String] = []

    static let source = """
    state chips = [["id": "all", "fixed": true], ["id": "a", "fixed": false], ["id": "b", "fixed": false], ["id": "c", "fixed": false], ["id": "add", "fixed": true]]
    VStack {
        ScrollView(.horizontal) {
            HStack(spacing: 8) {
                for chip in chips key chip.id {
                    Text(chip.id).frame(width: 60, height: 30).background(.accent).cornerRadius(15).id(chip.id).moveDisabled(chip.fixed)
                }.onMove { emit("move", from, to) }
            }
        }.frame(height: 30)
    }.background(.background)
    """

    private func makeView(_ source: String = HorizontalReorderTests.source, width: CGFloat = 400, rtl: Bool = false) throws -> LoomMacPageView {
        let doc = try LoomCompiler.compile(source)
        let view = openPage(document: try Document(data: doc.encoded()), context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: width, height: 100))
        if rtl { view.userInterfaceLayoutDirection = .rightToLeft }
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: width, height: 100), deferred: true)
        view.onEmit = { [weak self] name, args in self?.events.append(name + ":" + args.map { $0.text }.joined(separator: ",")) }
        window.contentView = view
        windows.append(window)
        view.updateNow()
        return view
    }

    private func event(_ type: NSEvent.EventType, _ p: NSPoint, in view: LoomMacPageView) -> NSEvent { LoomUITests.event(view, type, p, at: 0) }

    private func chip(_ view: LoomMacPageView, _ id: String) throws -> Element { try XCTUnwrap(view.element(id: id)) }

    private func center(_ view: LoomMacPageView, _ id: String) throws -> NSPoint {
        let r = view.rect(of: try chip(view, id))
        return NSPoint(x: r.midX, y: r.midY)
    }

    private func keys(_ view: LoomMacPageView) throws -> [String] {
        var found: Element?
        view.tree.forEachDescendant { if found == nil, $0.kind == .forEach { found = $0 } }
        return try XCTUnwrap(found).children.map { $0.key.text }
    }

    private func waitUntil(timeout: TimeInterval = 5, _ condition: () -> Bool) {
        let deadline = Date().addingTimeInterval(timeout)
        while !condition() && Date() < deadline {
            RunLoop.main.run(until: Date().addingTimeInterval(0.005))
        }
    }

    private func editingRows(held: Bool) throws -> LoomMacPageView {
        let direct = #".disabled(row == "b").onTap { emit("tap") }.onMenu { emit("menu") }"#
        return try makeView("""
        state draft = "\(held ? "Ada" : "")"
        VStack(spacing: 0) {
            TextField("Name", text: $draft).frame(height: 30).id("name")
            for row in ["a", "b", "c"] key row {
                Rect().frame(height: 20).fillWidth().id(row)\(held ? "" : direct)
            }.onMove(hold: \(held)) { emit("move", from, to, draft) }
            \(held ? #"Rect().frame(height: 20).onLook { emit("look") }"# : "")
        }
        """)
    }

    func testPressReleaseAndEscapeKeepTheProgrammaticallyFocusedFieldSelection() throws {
        let view = try editingRows(held: true)
        let window = try XCTUnwrap(view.window)
        window.orderFrontRegardless()
        XCTAssertTrue(view.focusField(id: "name", selectAll: true))
        XCTAssertEqual(view.focusedFieldId, "name")
        let editor = try XCTUnwrap(window.firstResponder as? LoomMacPageView)
        let selected = NSRange(location: 1, length: 2)
        editor.doCommand(by: #selector(NSResponder.moveToEndOfLine(_:)))
        for _ in 0..<2 { editor.doCommand(by: #selector(NSResponder.moveLeftAndModifySelection(_:))) }
        let point = try center(view, "a")
        view.onKeyboardFocus = { _ in }
        let schedule = LoomMacPageView.scheduleLongPressWork
        var hold: DispatchWorkItem?
        LoomMacPageView.scheduleLongPressWork = { _, work in hold = work }
        defer { LoomMacPageView.scheduleLongPressWork = schedule }
        for cancel in [false, true] {
            hold = nil
            NSApplication.shared.sendEvent(event(.leftMouseDown, point, in: view))
            XCTAssertTrue(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
            XCTAssertTrue(window.firstResponder === editor)
            XCTAssertEqual(editor.selectedRange(), selected)
            if cancel {
                let escape = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0,
                    windowNumber: window.windowNumber, context: nil, characters: "\u{1B}", charactersIgnoringModifiers: "\u{1B}", isARepeat: false, keyCode: 53))
                NSApplication.shared.sendEvent(escape)
                XCTAssertFalse(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
                XCTAssertTrue(try XCTUnwrap(hold).isCancelled)
            }
            NSApplication.shared.sendEvent(event(.leftMouseUp, point, in: view))
            XCTAssertFalse(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
            XCTAssertTrue(window.firstResponder === editor)
            XCTAssertEqual(editor.selectedRange(), selected)
        }
        var entry = editor.editing?.body
        XCTAssertEqual(entry?.text(), "Ada")
        XCTAssertEqual(events, [])
    }

    func testAPassiveCaptionInAMovableRowKeepsTheFieldSelection() throws {
        let view = try makeView("""
        state draft = "Ada"
        VStack(spacing: 0) {
            TextField("Name", text: $draft).frame(height: 30).id("name")
            for row in ["a", "b"] key row {
                Text("Plain caption").onLink { emit("link") }.frame(height: 30).id(row)
            }.onMove { emit("move", from, to) }
        }
        """)
        view.preservesPointerFocus = { _ in true }
        view.window?.makeFirstResponder(view)
        XCTAssertTrue(view.automationKey("tab"))
        let editor = try XCTUnwrap(view.window?.firstResponder as? LoomMacPageView)
        let selected = NSRange(location: 1, length: 2)
        editor.doCommand(by: #selector(NSResponder.moveToEndOfLine(_:)))
        for _ in 0..<2 { editor.doCommand(by: #selector(NSResponder.moveLeftAndModifySelection(_:))) }
        let start = try center(view, "a"), end = try center(view, "b")
        XCTAssertTrue(view.preservesPointerFocus?(start) == true)
        send(.leftMouseDown, to: view, start, at: 0)
        XCTAssertFalse(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
        send(.leftMouseDragged, to: view, end, at: 0)
        send(.leftMouseUp, to: view, end, at: 0)
        XCTAssertTrue(view.window?.firstResponder === editor)
        XCTAssertEqual(editor.selectedRange(), selected)
        XCTAssertEqual(events, [])
    }

    func testADecliningPagePluginSeesOnePressWithAProgrammaticallyFocusedField() throws {
        for look in [false, true] {
            let view = try makeView("""
            state draft = "Ada"
            VStack(spacing: 0) {
                TextField("Name", text: $draft).frame(height: 30).id("name")
                Rect().frame(height: 40).fillWidth().id("button").onTap { emit("tap") }
                \(look ? #"Rect().frame(height: 20).onLook { emit("look") }"# : "")
            }
            """)
            var presses = 0
            view.onHostPrimaryPointer = { event, _ in
                if event.type == .leftMouseDown { presses += 1 }
                return false
            }
            XCTAssertTrue(view.focusField(id: "name", selectAll: true))
            XCTAssertEqual(view.focusedFieldId, "name")
            XCTAssertNotNil(view.editing)
            let point = try center(view, "button")
            send(.leftMouseDown, to: view, point, at: 0)
            XCTAssertEqual(presses, 1)
            XCTAssertEqual(view.windowPress != nil, !look)
            send(.leftMouseUp, to: view, point, at: 0)
        }
    }

    func testDoubleClickDragSelectsWordsInAFixedRow() throws {
        let view = try makeView("""
        VStack {
            for row in ["a", "b"] key row {
                Text("alpha bravo gamma").font(size: 14).selectable().moveDisabled(row == "a").id(row)
            }.onMove { }
        }
        """)
        let text = try chip(view, "a")
        let box = try XCTUnwrap(view.text.box(text, maxWidth: text.frame.width))
        let frame = view.rect(of: text)
        func point(_ index: Int) -> CGPoint {
            let x = frame.minX + box.origins[0].x + CTLineGetOffsetForStringIndex(box.lines[0], index, nil) + 1
            return CGPoint(x: x, y: frame.midY)
        }
        send(.leftMouseDown, to: view, point(1), clicks: 2, at: 0)
        send(.leftMouseDragged, to: view, point(14), clicks: 2, at: 0.1)
        send(.leftMouseUp, to: view, point(14), clicks: 2, at: 0.2)
        XCTAssertEqual(view.selectedPageText?.text, "alpha bravo gamma")
    }

    func testAListeningPluginOnlyTakesTheRowPressItWants() throws {
        let view = try makeView("""
        state value = 0.5
        VStack(spacing: 0) {
            for row in ["a", "b"] key row {
                HStack(spacing: 0) {
                    Rect().frame(width: 60, height: 40)
                    Slider(value: $value).frame(width: 200).id(row)
                }
            }.onMove { }
        }
        """)
        var wants = false, presses = 0
        view.onHostPrimaryPointer = { event, _ in
            if wants && event.type == .leftMouseDown { presses += 1 }
            return wants
        }
        let slider = try center(view, "a")
        let grip = CGPoint(x: slider.x - 130, y: slider.y)
        let end = CGPoint(x: slider.x + 65, y: slider.y)
        send(.leftMouseDown, to: view, slider, at: 0)
        send(.leftMouseDragged, to: view, end, at: 0.1)
        send(.leftMouseUp, to: view, end, at: 0.2)
        XCTAssertGreaterThan(view.runtime.value(of: "value")?.asDouble ?? 0, 0.5)
        send(.leftMouseDown, to: view, grip, at: 0.3)
        XCTAssertTrue(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
        XCTAssertEqual(presses, 0)
        send(.leftMouseUp, to: view, grip, at: 0.4)
        wants = true
        send(.leftMouseDown, to: view, grip, at: 0.5)
        XCTAssertFalse(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
        XCTAssertEqual(presses, 1)
        send(.leftMouseUp, to: view, grip, at: 0.6)
    }

    func testPressPoliciesRunOnceBesideAMovableList() throws {
        let view = try makeView("""
        VStack(spacing: 0) {
            for row in ["a", "b"] key row { Rect().frame(height: 20) }.onMove { }
            Rect().frame(width: 100, height: 40).id("button").onTap { emit("tap") }
        }
        """)
        var checks = 0
        view.onHostPrimaryPointer = { _, _ in
            checks += 1
            return false
        }
        let point = try center(view, "button")
        send(.leftMouseDown, to: view, point, at: 0)
        XCTAssertEqual(checks, 1)
        send(.leftMouseUp, to: view, point, at: 0.1)
        XCTAssertEqual(events, ["tap:"])
    }

    func testRowPressWithALookHandlerTakesFocusWhenThereIsNoEditor() throws {
        for callback in [false, true] {
            let view = try editingRows(held: true)
            let window = try XCTUnwrap(view.window)
            window.makeFirstResponder(nil)
            var focused = false
            if callback { view.onKeyboardFocus = { focused = $0 } }
            let point = try center(view, "a")
            send(.leftMouseDown, to: view, point, at: 0)
            XCTAssertTrue(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
            XCTAssertTrue(window.firstResponder === view)
            XCTAssertEqual(focused, callback)
            send(.leftMouseUp, to: view, point, at: 0)
        }
    }

    func testLiftingAnotherRowAfterTabCommitsMarkedTextAndDropsOnce() throws {
        let view = try editingRows(held: false)
        view.window?.makeFirstResponder(view)
        XCTAssertTrue(view.automationKey("tab"))
        XCTAssertEqual(view.focusedFieldId, "name")
        let editor = try XCTUnwrap(view.window?.firstResponder as? LoomMacPageView)
        editor.insertText("Ada", replacementRange: NSRange(location: NSNotFound, length: 0))
        let start = try center(view, "a"), end = try center(view, "c")
        let selected = NSRange(location: 1, length: 2)
        editor.doCommand(by: #selector(NSResponder.moveToEndOfLine(_:)))
        for _ in 0..<2 { editor.doCommand(by: #selector(NSResponder.moveLeftAndModifySelection(_:))) }
        view.onKeyboardFocus = { _ in }
        let disabled = try center(view, "b")
        send(.leftMouseDown, to: view, disabled, at: 0)
        XCTAssertFalse(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
        send(.leftMouseUp, to: view, disabled, at: 0)
        XCTAssertTrue(view.window?.firstResponder === editor)
        XCTAssertEqual(editor.selectedRange(), selected)
        var entry = editor.editing?.body
        XCTAssertEqual(entry?.text(), "Ada")
        editor.setMarkedText("に", selectedRange: NSRange(location: 1, length: 0), replacementRange: selected)
        send(.leftMouseDown, to: view, start, at: 0)
        XCTAssertTrue(view.windowPress != nil)
        XCTAssertTrue(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
        XCTAssertTrue(view.window?.firstResponder === editor)
        XCTAssertTrue(editor.hasMarkedText())
        XCTAssertEqual(view.focusedFieldId, "name")
        send(.leftMouseDragged, to: view, end, at: 0)
        view.updateNow()
        XCTAssertEqual(rowHole(view), 2)
        XCTAssertNil(view.focusedFieldId)
        XCTAssertTrue(view.window?.firstResponder === view)
        XCTAssertFalse(editor.hasMarkedText())
        send(.leftMouseUp, to: view, end, at: 0)
        waitUntil { view.session.handle?.motion.map { $0.flags & 32 != 0 } != true }
        XCTAssertEqual(events, ["move:0,2,Aに"])
    }

    func testSliderDragsWithAProgrammaticallyFocusedEditor() throws {
        for movable in [false, true] {
            let view = try makeView("""
            state draft = "Ada"
            state value = 0.5
            VStack {
                TextField("Name", text: $draft).frame(height: 30).id("name")
                Slider(value: $value).frame(width: 200).id("slider")
                \(movable ? #"for row in [1, 2] key row { Rect().frame(height: 8) }.onMove { emit("move", from, to) }"# : "")
            }
            """)
            view.window?.orderFrontRegardless()
            XCTAssertTrue(view.focusField(id: "name", selectAll: true))
            XCTAssertEqual(view.focusedFieldId, "name")
            let start = try center(view, "slider")
            let end = NSPoint(x: start.x + 65, y: start.y)
            NSApplication.shared.sendEvent(event(.leftMouseDown, start, in: view))
            XCTAssertTrue(view.windowPress != nil)
            NSApplication.shared.sendEvent(event(.leftMouseDragged, end, in: view))
            XCTAssertGreaterThan(view.runtime.value(of: "value")?.asDouble ?? 0, 0.5)
            NSApplication.shared.sendEvent(event(.leftMouseUp, end, in: view))
        }
    }

    func testNextPressFinishesTheDropBeforeCallingAPluginOrTapping() throws {
        for claimed in [false, true] {
            events.removeAll()
            let view = try makeView("""
            state rows = ["a", "b", "c"]
            VStack(spacing: 0) {
                for row in rows key row {
                    Rect().frame(height: 20).fillWidth().background(.accent).id(row)
                }.onMove { emit("move", from, to) }
                Rect().frame(height: 20).fillWidth().background(.accent).id("button").onTap { emit("tap") }
            }
            """)
            view.window?.orderFrontRegardless()
            view.frameClock.useManualTime(period: 1.0 / 60)
            let first = try center(view, "a")
            let second = try center(view, "b")
            let third = try center(view, "c")
            let button = try center(view, "button")
            if claimed {
                view.onHostPrimaryPointer = { [weak self] event, point in
                    guard abs(button.y - point.y) < 1 else { return false }
                    if event.type == .leftMouseDown { self?.events.append("plugin") }
                    return true
                }
            }
            let end = CGPoint(x: third.x, y: third.y + 5)
            for (type, point) in [(.leftMouseDown, first), (.leftMouseDragged, second), (.leftMouseDragged, end), (.leftMouseUp, end)] as [(NSEvent.EventType, CGPoint)] {
                NSApplication.shared.sendEvent(event(type, point, in: view))
            }
            XCTAssertTrue(view.session.handle?.motion.map { $0.flags & 32 != 0 } == true)
            XCTAssertFalse(view.windowPress != nil)
            XCTAssertTrue(events.isEmpty)
            NSApplication.shared.sendEvent(event(.leftMouseDown, button, in: view))
            XCTAssertEqual(events, claimed ? ["move:0,2", "plugin"] : ["move:0,2"])
            NSApplication.shared.sendEvent(event(.leftMouseUp, button, in: view))
            XCTAssertEqual(events, claimed ? ["move:0,2", "plugin"] : ["move:0,2", "tap:"])
        }
    }

    func testAChipFixedInsideAnIfDoesNotLift() throws {
        let view = try makeView(HorizontalReorderTests.source.replacingOccurrences(of: """
        Text(chip.id).frame(width: 60, height: 30).background(.accent).cornerRadius(15).id(chip.id).moveDisabled(chip.fixed)
        """, with: """
        if chip.fixed { Text(chip.id).frame(width: 60, height: 30).id(chip.id).moveDisabled(true) } else { Text(chip.id).frame(width: 60, height: 30).id(chip.id) }
        """))
        let start = try center(view, "all")
        view.mouseDown(with: event(.leftMouseDown, start, in: view))
        view.mouseDragged(with: event(.leftMouseDragged, NSPoint(x: start.x + 35, y: start.y), in: view))
        XCTAssertNil(rowHole(view))
        view.mouseUp(with: event(.leftMouseUp, NSPoint(x: start.x + 35, y: start.y), in: view))
    }

    func testAChipDragsAlongXWithAClearPlateAndNoGap() throws {
        let view = try makeView()
        let a = try chip(view, "a")
        let initialY = view.rect(of: a).minY
        let start = try center(view, "a")
        view.mouseDown(with: event(.leftMouseDown, start, in: view))
        view.mouseDragged(with: event(.leftMouseDragged, NSPoint(x: start.x, y: start.y + 40), in: view))
        XCTAssertNil(rowHole(view), "moving across the strip doesn't start a horizontal drag")
        view.mouseDragged(with: event(.leftMouseDragged, NSPoint(x: start.x + 35, y: start.y), in: view))
        let c = try center(view, "c")
        view.mouseDragged(with: event(.leftMouseDragged, NSPoint(x: c.x, y: start.y + 12), in: view))
        XCTAssertEqual(rowHole(view), 3)
        view.updateNow()
        XCTAssertNotNil(view.display.liftRoot)
        XCTAssertEqual(view.rect(of: a).minY, initialY)
        XCTAssertEqual(try keys(view), ["all", "b", "c", "a", "add"])
        view.mouseUp(with: event(.leftMouseUp, NSPoint(x: c.x, y: start.y), in: view))
        XCTAssertEqual(events, [])
        waitUntil { rowHole(view) == nil }
        XCTAssertNil(rowHole(view))
        XCTAssertEqual(events, ["move:1,3"])
        XCTAssertEqual(view.rect(of: a).minX, view.rect(of: try chip(view, "c")).maxX + 8)
    }

    func testTheFixedChipsNeitherLiftNorTakeTheHole() throws {
        let view = try makeView()
        let start = try center(view, "b")
        let first = try center(view, "all")
        view.mouseDown(with: event(.leftMouseDown, start, in: view))
        view.mouseDragged(with: event(.leftMouseDragged, NSPoint(x: start.x - 40, y: start.y), in: view))
        view.mouseDragged(with: event(.leftMouseDragged, NSPoint(x: first.x - 20, y: start.y), in: view))
        XCTAssertEqual(try keys(view), ["all", "b", "a", "c", "add"], "the hole stops at the first movable chip")
        view.mouseUp(with: event(.leftMouseUp, NSPoint(x: first.x - 20, y: start.y), in: view))
        waitUntil { rowHole(view) == nil }
        XCTAssertEqual(events, ["move:2,1"])
        let add = try center(view, "add")
        view.mouseDown(with: event(.leftMouseDown, add, in: view))
        view.mouseDragged(with: event(.leftMouseDragged, NSPoint(x: add.x - 80, y: add.y), in: view))
        XCTAssertNil(rowHole(view), "a fixed chip doesn't lift")
        view.mouseUp(with: event(.leftMouseUp, NSPoint(x: add.x - 80, y: add.y), in: view))
        XCTAssertEqual(try keys(view), ["all", "b", "a", "c", "add"])
    }

    func testAutoscrollPastTheRightEdge() throws {
        let view = try makeView(width: 200)
        var strip: Element?
        view.tree.forEachDescendant { if strip == nil, $0.kind == .hscroll { strip = $0 } }
        let scroll = try XCTUnwrap(strip)
        let p = try center(view, "a")
        view.mouseDown(with: event(.leftMouseDown, p, in: view))
        view.mouseDragged(with: event(.leftMouseDragged, NSPoint(x: p.x + 40, y: p.y), in: view))
        XCTAssertEqual(scroll.scrollOffset.x, 0)
        view.mouseDragged(with: event(.leftMouseDragged, NSPoint(x: 212, y: p.y), in: view))
        XCTAssertEqual(scroll.scrollOffset.x, 12)
        view.mouseUp(with: event(.leftMouseUp, NSPoint(x: 212, y: p.y), in: view))
        waitUntil { rowHole(view) == nil }
    }

    func testVoiceOverMovesEarlierAndLater() throws {
        let view = try makeView()
        XCTAssertEqual(spokenActions(view, try chip(view, "a")).map(\.name), ["Move Later"])
        XCTAssertEqual(spokenActions(view, try chip(view, "b")).map(\.name), ["Move Earlier", "Move Later"])
        XCTAssertEqual(spokenActions(view, try chip(view, "c")).map(\.name), ["Move Earlier"])
        XCTAssertEqual(spokenActions(view, try chip(view, "all")).map(\.name), [])
        XCTAssertEqual(spokenActions(view, try chip(view, "b")).last?.handler?(), true)
        XCTAssertEqual(events, ["move:2,3"])
        XCTAssertEqual(spokenActions(view, try chip(view, "b")).map(\.name), ["Move Earlier"])
        XCTAssertEqual(spokenActions(view, try chip(view, "c")).map(\.name), ["Move Earlier", "Move Later"])
    }
}
