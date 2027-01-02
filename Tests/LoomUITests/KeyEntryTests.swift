import AppKit
import LoomCoreAnimationCA
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

func fieldPasteboard(_ test: XCTestCase) -> NSPasteboard {
    let board = NSPasteboard.withUniqueName()
    let previous = LoomHostPasteboard.board
    LoomHostPasteboard.board = board
    test.addTeardownBlock {
        LoomHostPasteboard.board = previous
        board.releaseGlobally()
    }
    return board
}

final class PasteboardReads: NSObject, NSPasteboardItemDataProvider {
    var count = 0

    func pasteboard(_ pasteboard: NSPasteboard?, item: NSPasteboardItem, provideDataForType type: NSPasteboard.PasteboardType) {
        count += 1
        item.setString("7", forType: type)
    }
}

final class ImagesAskedWhileDrawing: LoomImageSource {
    var asked: () -> Void = {}

    func handles(_ name: String) -> Bool { true }

    func loadImage(_ name: String, size: CGSize, scale: CGFloat, update: @escaping (CGImage?, Bool) -> Void) -> LoomImageRequest? {
        let now = asked
        asked = {}
        now()
        return nil
    }
}

final class KeyEntryTests: XCTestCase {
    func make(text: String = "12.5", selection: [Int] = [4, 4], locked: Bool = false) throws -> (NSWindow, LoomMacPageView) {
        let doc = try LoomCompiler.compile("""
        state text = "\(text)"
        state sel = \(selection)
        state locked = \(locked)
        state edits = []
        state submits = 0
        VStack(spacing: 0) {
            Button("Before") { }.id("before")
            ZStack {
                Text(text)
                KeyEntry(text: text, selection: sel).fillWidth().fillHeight().id("entry").disabled(locked)
                    .accessibility(label: "Amount", value: text + " TON")
                    .onChange { edits = edits + [newValue] }.onTap { submits += 1 }
            }.frame(width: 200, height: 40)
            Button("After") { }.id("after")
        }.padding(20)
        """)
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 200))
        let view = openPage(document: doc, context: LoomUIContext(theme: .light, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 300, height: 200), trust: .app)
        window.contentView = view
        view.updateNow()
        return (window, view)
    }

    func entry(_ view: LoomMacPageView) throws -> LoomAccessibilityElement {
        let e = try XCTUnwrap(view.element(id: "entry"))
        XCTAssertEqual(e.kind, .keyEntry)
        return try XCTUnwrap(view.accessibilityChildren()?.compactMap { $0 as? LoomAccessibilityElement }.first { $0.accessibilityRole() == .textField })
    }

    func key(_ code: UInt16, _ entry: LoomMacPageView, _ characters: String, _ flags: NSEvent.ModifierFlags = []) {
        let event = NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: entry.window?.windowNumber ?? 0, context: nil, characters: characters, charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code)!
        entry.keyDown(with: event)
    }

    func edits(_ view: LoomMacPageView) -> [LoomRecord] {
        guard case let .list(items) = view.runtime.value(of: "edits") ?? .null else { return [] }
        return items.compactMap { item -> LoomRecord? in
            guard case let .record(fields) = item else { return nil }
            return fields
        }
    }

    func describe(_ fields: LoomRecord) -> String {
        let kind = fields["kind"]?.text ?? ""
        switch kind {
        case "insert", "paste", "set": return kind + ":" + (fields["text"]?.text ?? "")
        case "command": return (fields["name"]?.text ?? "") + (fields["shift"]?.isTruthy == true ? "+shift" : "")
        case "focus": return fields["focused"]?.isTruthy == true ? "focus" : "blur"
        case "select": return "select:\(fields["start"]?.asInt ?? -1)-\(fields["end"]?.asInt ?? -1)"
        default: return kind
        }
    }

    func log(_ view: LoomMacPageView) -> [String] {
        edits(view).map(describe).filter { $0 != "focus" && $0 != "blur" }
    }

    func testItIsAFocusableEntryOverTheElementWithoutAView() throws {
        let (window, view) = try make()
        let field = try entry(view)
        let e = try XCTUnwrap(view.element(id: "entry"))
        XCTAssertEqual(field.accessibilityFrame().size, e.frame.size)
        XCTAssertEqual(field.accessibilityValue() as? String, "12.5")
        XCTAssertEqual(field.accessibilitySelectedTextRange(), NSRange(location: 4, length: 0))
        XCTAssertTrue(view.subviews.isEmpty)
        XCTAssertTrue(view.textInputResponder(id: "entry") === view)
        view.focus(e)
        XCTAssertTrue(window.firstResponder === view && view.focusedFieldId == "entry")
        XCTAssertTrue(view.focusedFieldId == "entry")
        XCTAssertTrue(view.isEditable)
        XCTAssertTrue(view.keyFieldTakes(123))
        XCTAssertEqual(edits(view).map(describe), ["focus"])
    }

    func testTypedCharactersAndEditingKeysArriveAsRecords() throws {
        let (window, view) = try make()
        view.focusField(id: "entry")
        key(18, view, "1")
        key(47, view, ".")
        key(43, view, ",")
        key(51, view, "\u{7F}")
        key(117, view, "\u{F728}")
        key(123, view, "\u{F702}")
        key(124, view, "\u{F703}")
        key(123, view, "\u{F702}", .shift)
        key(115, view, "\u{F729}")
        key(119, view, "\u{F72B}")
        key(119, view, "\u{F72B}", .shift)
        key(126, view, "\u{F700}")
        key(125, view, "\u{F701}")
        key(123, view, "\u{F702}", .command)
        key(124, view, "\u{F703}", .command)
        XCTAssertEqual(log(view), [
            "insert:1", "insert:.", "insert:,", "deleteBackward", "deleteForward",
            "left", "right", "left+shift", "home", "end", "end+shift", "home", "end", "home", "end",
        ])
    }

    func testReturnSubmitsTabMovesFocusAndSelectAllIsACommand() throws {
        let (window, view) = try make()
        view.focusField(id: "entry")
        key(36, view, "\r")
        XCTAssertEqual(view.runtime.value(of: "submits")?.asInt, 1)
        view.selectAll(nil)
        XCTAssertEqual(log(view), ["selectAll"])
        key(48, view, "\t")
        XCTAssertFalse(window.firstResponder === view && view.focusedFieldId == "entry")
        let target = try XCTUnwrap(view.element(id: "after"))
        XCTAssertEqual((view.accessibilityFocusedUIElement as? LoomAccessibilityElement)?.rustItem?.identity, try XCTUnwrap(view.read.elements.first { $0.value === target }?.key))
        XCTAssertEqual(edits(view).map(describe).last, "blur")
    }

    func testPasteSendsThePasteboardTextAndCopyTakesTheSelection() throws {
        let (window, view) = try make(text: "1234.5", selection: [1, 3])
        view.focusField(id: "entry")
        let pasteboard = fieldPasteboard(self)
        view.copy(nil)
        XCTAssertEqual(pasteboard.string(forType: .string), "23")
        pasteboard.clearContents()
        pasteboard.setString("7,25", forType: .string)
        view.paste(nil)
        view.cut(nil)
        XCTAssertEqual(pasteboard.string(forType: .string), "23")
        XCTAssertEqual(log(view), ["paste:7,25", "cut"])
        XCTAssertEqual(pasteboard.pasteboardItems?.map(\.types), [[.string]])
    }

    func testTheMenuOffersPasteOnlyWithTextOnThePasteboard() throws {
        let (window, view) = try make(text: "12345", selection: [1, 3])
        let pasteboard = fieldPasteboard(self)
        defer { window.close() }
        func enabled(_ action: Selector) -> Bool { view.validateUserInterfaceItem(NSMenuItem(title: "", action: action, keyEquivalent: "")) }
        view.focusField(id: "entry")
        pasteboard.clearContents()
        XCTAssertFalse(enabled(#selector(NSText.paste(_:))))
        pasteboard.setData(Data([1]), forType: .png)
        XCTAssertFalse(enabled(#selector(NSText.paste(_:))))
        pasteboard.clearContents()
        pasteboard.setString("7", forType: .string)
        XCTAssertTrue(enabled(#selector(NSText.paste(_:))))
        XCTAssertTrue(enabled(#selector(NSText.copy(_:))))
        XCTAssertTrue(enabled(#selector(NSText.cut(_:))))
        XCTAssertTrue(enabled(#selector(NSResponder.selectAll(_:))))
        XCTAssertEqual(log(view), [])
    }

    func testARemovedEntryKeepsNoTextAndGivesUpTheKeyboard() throws {
        let doc = try LoomCompiler.compile("""
        state shown = true
        state edits = []
        VStack { if shown { KeyEntry(text: "12345", selection: [1, 3]).frame(width: 100, height: 30).id("entry").onChange { edits = edits + [newValue] } } }
        """)
        let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 100))
        let window = makeWindow(view)
        defer { window.close() }
        view.updateNow()
        let field = try entry(view)
        view.focusField(id: "entry")
        XCTAssertEqual(field.accessibilitySelectedText(), "23")
        view.runtime.set("shown", .bool(false))
        view.updateNow()
        XCTAssertEqual([field.accessibilityValue() as? String, field.accessibilitySelectedText()], ["", ""])
        XCTAssertFalse(window.firstResponder === view && view.focusedFieldId == "entry")
        XCTAssertEqual(edits(view).map(describe), ["focus", "blur"])
    }

    func testAHiddenEntryReportsThatItLeftInTheSameUpdate() throws {
        for part in ["hidden(away)", "opacity(away ? 0 : 1)"] {
            let doc = try LoomCompiler.compile("""
            state away = false
            state edits = []
            VStack { VStack { KeyEntry(text: "12345", selection: [1, 3]).frame(width: 100, height: 30).id("entry").onChange { edits = edits + [newValue] } }.\(part) }
            """)
            let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 100))
            let window = makeWindow(view)
            defer { window.close() }
            view.updateNow()
            let field = try entry(view)
            view.focusField(id: "entry")
            view.runtime.set("away", .bool(true))
            view.updateNow()
            XCTAssertFalse(window.firstResponder === view && view.focusedFieldId == "entry", part)
            XCTAssertEqual(field.accessibilityValue() as? String, "", part)
            XCTAssertEqual(edits(view).map(describe), ["focus", "blur"], part)
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.1))
            XCTAssertEqual(edits(view).map(describe), ["focus", "blur"], part)
        }
    }

    func testClicksReportThePointAndWhetherTheEntryWasFocused() throws {
        let (window, view) = try make()
        let frame = try XCTUnwrap(view.pageRect(id: "entry"))
        let point = view.convert(CGPoint(x: frame.minX + 30, y: frame.minY + 10), to: nil)
        let down = NSEvent.mouseEvent(with: .leftMouseDown, location: point, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
        let up = NSEvent.mouseEvent(with: .leftMouseUp, location: point, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 0)!
        XCTAssertTrue(view.acceptsFirstMouse(for: down))
        view.mouseDown(with: down)
        view.mouseUp(with: up)
        view.mouseDown(with: down)
        let clicks = edits(view).filter { $0["kind"]?.text == "click" }
        XCTAssertEqual(clicks.count, 2)
        XCTAssertEqual(clicks.map { $0["wasFocused"]?.isTruthy }, [false, true])
        XCTAssertEqual(clicks.first?["x"]?.asDouble ?? -1, 30, accuracy: 0.001)
        XCTAssertTrue(window.firstResponder === view && view.focusedFieldId == "entry")
    }

    func testLockedEntryIgnoresEdits() throws {
        let (window, view) = try make(locked: true)
        let field = try entry(view)
        view.focusField(id: "entry")
        key(18, view, "1")
        key(51, view, "\u{7F}")
        view.paste(nil)
        view.selectAll(nil)
        field.setAccessibilityValue("5")
        XCTAssertFalse(field.accessibilityPerformConfirm())
        XCTAssertEqual(log(view), [])
    }

    func testTheClipboardIsReadOnlyByAnAllowedPasteOrItsMenuItem() throws {
        let pasteboard = fieldPasteboard(self)
        for (state, pastes) in [("locked", true), ("busy", true), ("locked", false), ("busy", false)] {
            let doc = try LoomCompiler.compile("""
            state locked = false
            state busy = false
            state edits = []
            VStack { KeyEntry(text: "12345", selection: [1, 3]).disabled(locked).frame(width: 100, height: 30).id("entry").onChange { edits = edits + [newValue] } }.busy(busy)
            """)
            let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 100))
            let window = makeWindow(view)
            defer { window.close() }
            view.updateNow()
            let reads = PasteboardReads(), item = NSPasteboardItem()
            item.setDataProvider(reads, forTypes: [.string])
            pasteboard.clearContents()
            pasteboard.writeObjects([item])
            func read() -> Bool {
                if pastes { view.paste(nil); return !log(view).isEmpty }
                return view.validateUserInterfaceItem(NSMenuItem(title: "", action: #selector(NSText.paste(_:)), keyEquivalent: ""))
            }
            view.focusField(id: "entry")
            view.selectAll(nil)
            for action in [#selector(NSText.copy(_:)), #selector(NSText.cut(_:)), #selector(NSResponder.selectAll(_:))] {
                XCTAssertTrue(view.validateUserInterfaceItem(NSMenuItem(title: "", action: action, keyEquivalent: "")))
            }
            view.runtime.set("edits", .list([]))
            view.runtime.set(state, .bool(true))
            view.updateNow()
            XCTAssertFalse(read(), state)
            XCTAssertEqual(reads.count, 0, state)
            view.runtime.set(state, .bool(false))
            view.updateNow()
            XCTAssertTrue(read(), state)
            XCTAssertEqual(reads.count, 1, state)
        }
    }

    func testAWindowFreedWithAFocusedFieldLeavesItOnce() throws {
        for handler in ["", ".onChange { edits = edits + [newValue] }"] {
            for change in ["", "count"] {
                let view = openPage(document: try LoomCompiler.compile("""
                state edits = []
                state count = 0
                VStack { Text("\\(count)"); KeyEntry(text: "1", selection: [1, 1]).frame(width: 100, height: 30).id("entry")\(handler) }
                """), frame: NSRect(x: 0, y: 0, width: 300, height: 100))
                weak var freed: NSWindow?
                try autoreleasepool {
                    let window = NSWindow(contentRect: view.frame, styleMask: .titled, backing: .buffered, defer: true)
                    window.isReleasedWhenClosed = false
                    window.contentView?.addSubview(view)
                    freed = window
                    view.updateNow()
                    XCTAssertTrue(view.focusField(id: "entry"))
                    if !change.isEmpty { view.runtime.set(change, .int(1)) }
                }
                XCTAssertNil(freed)
                XCTAssertNil(view.window)
                view.updateNow()
                XCTAssertEqual(edits(view).map(describe), handler.isEmpty ? [] : ["focus", "blur"])
            }
        }
    }

    func testKeysThatComeWhileThePageDrawsArriveInOrder() throws {
        for focusesBefore in [true, false] {
            let images = ImagesAskedWhileDrawing()
            let view = openPage(document: try LoomCompiler.compile("""
            state edits = []
            state pictured = false
            VStack { KeyEntry(text: "1", selection: [1, 1]).frame(width: 100, height: 30).id("entry").onChange { edits = edits + [newValue] }; if pictured { Image("peer:1").frame(width: 20, height: 20) } }
            """), frame: NSRect(x: 0, y: 0, width: 300, height: 100), images: images)
            let window = makeWindow(view)
            defer { window.close() }
            view.updateNow()
            if focusesBefore {
                view.focusField(id: "entry")
                view.insertText("1", replacementRange: NSRange(location: NSNotFound, length: 0))
            }
            var early: [String]?
            images.asked = {
                view.focusField(id: "entry")
                view.insertText("2", replacementRange: NSRange(location: NSNotFound, length: 0))
                view.insertText("3", replacementRange: NSRange(location: NSNotFound, length: 0))
                early = self.edits(view).map(self.describe)
            }
            view.runtime.set("pictured", .bool(true))
            view.updateNow()
            view.updateNow()
            let before = focusesBefore ? ["focus", "insert:1"] : []
            XCTAssertEqual(early, before)
            view.insertText("4", replacementRange: NSRange(location: NSNotFound, length: 0))
            XCTAssertEqual(edits(view).map(describe), before + (focusesBefore ? [] : ["focus"]) + ["insert:2", "insert:3", "insert:4"])
        }
    }

    func testAKeyAfterThePageLostItsFocusTakesItBack() throws {
        let (window, view) = try make()
        view.focusField(id: "entry")
        for text in ["1", "2"] {
            view.send([.int(16), .int(-1)])
            view.insertText(text, replacementRange: NSRange(location: NSNotFound, length: 0))
        }
        XCTAssertEqual(edits(view).map(describe), ["focus", "blur", "focus", "insert:1", "blur", "focus", "insert:2"])
    }

    func testPastingWithoutTextOnThePasteboardSendsNothing() throws {
        let (window, view) = try make()
        let pasteboard = fieldPasteboard(self)
        view.focusField(id: "entry")
        pasteboard.clearContents()
        view.paste(nil)
        view.insertText("", replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertEqual(log(view), [])
    }

    func testAnEntryLockedOrBusyBeforeItsFocusCanBeCopiedAndLeftWithTab() throws {
        let pasteboard = fieldPasteboard(self)
        for (own, modifiers) in [(".disabled(true)", ""), ("", ".busy(true)")] {
            for (flags, next) in [(NSEvent.ModifierFlags(), "after"), (.shift, "before")] {
                let doc = try LoomCompiler.compile("""
                state edits = []
                VStack {
                    Button("Before") { }.id("before")
                    VStack { KeyEntry(text: "12345", selection: [1, 3])\(own).frame(width: 100, height: 30).id("entry").onChange { edits = edits + [newValue] } }\(modifiers)
                    Button("After") { }.id("after")
                }
                """)
                let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 200))
                let window = makeWindow(view)
                defer { window.close() }
                view.updateNow()
                XCTAssertTrue(view.focusField(id: "entry"), own + modifiers)
                XCTAssertTrue(view.validateUserInterfaceItem(NSMenuItem(title: "", action: #selector(NSText.copy(_:)), keyEquivalent: "")), own + modifiers)
                XCTAssertTrue(view.validateUserInterfaceItem(NSMenuItem(title: "", action: nil, keyEquivalent: "")), own + modifiers)
                XCTAssertTrue(view.validateUserInterfaceItem(NSMenuItem(title: "", action: Selector(("undo:")), keyEquivalent: "")), own + modifiers)
                pasteboard.clearContents()
                view.copy(nil)
                XCTAssertEqual(pasteboard.string(forType: .string), "23", own + modifiers)
                view.cut(nil)
                XCTAssertEqual(edits(view).map(describe), ["focus"], own + modifiers)
                key(48, view, "\t", flags)
                XCTAssertEqual(edits(view).map(describe), ["focus", "blur"], own + modifiers)
                let target = try XCTUnwrap(view.element(id: next))
                XCTAssertEqual((view.accessibilityFocusedUIElement as? LoomAccessibilityElement)?.rustItem?.identity, try XCTUnwrap(view.read.elements.first { $0.value === target }?.key), own + modifiers)
            }
        }
    }

    func testVoiceOverReadsRangesInUTF16AndNoEmptyLabels() throws {
        let (_, view) = try make(text: "1🇫🇷5", selection: [1, 2])
        let spoken = try entry(view)
        XCTAssertEqual(spoken.accessibilityVisibleCharacterRange(), NSRange(location: 0, length: 6))
        XCTAssertEqual(spoken.accessibilitySelectedTextRange(), NSRange(location: 1, length: 4))
        XCTAssertEqual(spoken.accessibilityString(for: NSRange(location: 5, length: 40)), "5")
        XCTAssertEqual(spoken.accessibilityString(for: NSRange(location: 1, length: 4)), "🇫🇷")
        XCTAssertEqual(spoken.accessibilityString(for: NSRange(location: 40, length: 2)), "")
        let plain = openPage(document: try LoomCompiler.compile("VStack { KeyEntry(text: \"1\", selection: [1, 1]).frame(width: 100, height: 30).id(\"entry\") }"), frame: NSRect(x: 0, y: 0, width: 300, height: 100))
        let window = makeWindow(plain)
        defer { window.close() }
        plain.updateNow()
        XCTAssertNil(try entry(plain).accessibilityLabel())
        XCTAssertNil(try entry(plain).accessibilityValueDescription())
    }

    func testVoiceOverCannotEditOrSubmitABusyEntry() throws {
        let doc = try LoomCompiler.compile("""
        state saving = true
        state edits = []
        state submits = 0
        VStack {
            KeyEntry(text: "5", selection: [1, 1]).frame(width: 100, height: 30).id("entry")
                .onChange { edits = edits + [newValue] }.onTap { submits += 1 }
        }.busy(saving)
        """)
        let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 100))
        let window = makeWindow(view)
        defer { window.close() }
        view.updateNow()
        let field = try entry(view)
        XCTAssertTrue(view.accessibilityChildren()?.contains { ($0 as AnyObject) === field } ?? false)
        field.setAccessibilityValue("7")
        field.setAccessibilitySelectedTextRange(NSRange(location: 0, length: 1))
        XCTAssertFalse(field.accessibilityPerformConfirm())
        XCTAssertEqual(log(view), [])
        XCTAssertEqual(view.runtime.value(of: "submits")?.asInt, 0)
        view.runtime.set("saving", .bool(false))
        view.updateNow()
        field.setAccessibilityValue("7")
        XCTAssertTrue(field.accessibilityPerformConfirm())
        XCTAssertEqual(log(view), ["set:7"])
        XCTAssertEqual(view.runtime.value(of: "submits")?.asInt, 1)
    }

    func testABusyEntryTakesNoTextSelectionOrDragFromOutsideTheKeyboard() throws {
        let doc = try LoomCompiler.compile("""
        state saving = false
        state edits = []
        state submits = 0
        VStack {
            KeyEntry(text: "12", selection: [0, 1]).frame(width: 100, height: 30).id("entry")
                .onChange { edits = edits + [newValue] }.onTap { submits += 1 }
        }.busy(saving)
        """)
        let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 100))
        let window = makeWindow(view)
        defer { window.close() }
        view.updateNow()
        let frame = try XCTUnwrap(view.pageRect(id: "entry"))
        func event(_ type: NSEvent.EventType, _ x: CGFloat) -> NSEvent {
            let point = view.convert(CGPoint(x: frame.minX + x, y: frame.minY + 10), to: nil)
            return NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1)!
        }
        func enabled(_ action: Selector) -> Bool { view.validateUserInterfaceItem(NSMenuItem(title: "", action: action, keyEquivalent: "")) }
        view.mouseDown(with: event(.leftMouseDown, 20))
        XCTAssertTrue(enabled(#selector(NSResponder.selectAll(_:))))
        view.runtime.set("saving", .bool(true))
        view.updateNow()
        view.mouseDragged(with: event(.leftMouseDragged, 60))
        view.insertText("7", replacementRange: NSRange(location: NSNotFound, length: 0))
        view.doCommand(by: #selector(NSResponder.deleteBackward(_:)))
        view.doCommand(by: #selector(NSResponder.insertNewline(_:)))
        view.selectAll(nil)
        XCTAssertEqual(log(view), ["click"])
        XCTAssertEqual(view.runtime.value(of: "submits")?.asInt, 0)
        XCTAssertFalse(enabled(#selector(NSResponder.selectAll(_:))))
        XCTAssertFalse(enabled(#selector(NSText.cut(_:))))
        XCTAssertTrue(enabled(#selector(NSText.copy(_:))))
        view.runtime.set("saving", .bool(false))
        view.updateNow()
        view.insertText("7", replacementRange: NSRange(location: NSNotFound, length: 0))
        XCTAssertEqual(log(view), ["click", "insert:7"])
    }

    func testVoiceOverSeesATextFieldAndCanSetItsValue() throws {
        let (window, view) = try make(text: "1234.5", selection: [2, 4])
        let field = try entry(view)
        XCTAssertEqual(field.accessibilityRole(), .textField)
        XCTAssertEqual(field.accessibilityLabel(), "Amount")
        XCTAssertEqual(field.accessibilityValue() as? String, "1234.5")
        XCTAssertEqual(field.accessibilityValueDescription(), "1234.5 TON")
        XCTAssertEqual(field.accessibilitySelectedTextRange(), NSRange(location: 2, length: 2))
        XCTAssertEqual(field.accessibilitySelectedText(), "34")
        XCTAssertEqual(field.accessibilityNumberOfCharacters(), 6)
        XCTAssertTrue(field.isAccessibilitySelectorAllowed(#selector(NSAccessibilityElement.setAccessibilityValue(_:))))
        XCTAssertTrue(view.accessibilityChildren()?.contains { ($0 as AnyObject) === field } ?? false)
        field.setAccessibilityValue("7")
        field.setAccessibilitySelectedTextRange(NSRange(location: 1, length: 3))
        XCTAssertEqual(log(view), ["set:7", "select:1-4"])
        field.setAccessibilityFocused(true)
        XCTAssertTrue(window.firstResponder === view && view.focusedFieldId == "entry")
    }

    func testTheDocumentDrivesTextAndSelection() throws {
        let (_, view) = try make()
        let field = try entry(view)
        view.runtime.set("text", .string("9.75"))
        view.runtime.set("sel", .list([.int(0), .int(4)]))
        view.updateNow()
        XCTAssertEqual(field.accessibilityValue() as? String, "9.75")
        XCTAssertEqual(field.accessibilitySelectedTextRange(), NSRange(location: 0, length: 4))
        XCTAssertEqual(field.accessibilitySelectedText(), "9.75")
    }

    func testADragAfterThePressReportsItsPointUntilTheRelease() throws {
        let (window, view) = try make()
        let frame = try XCTUnwrap(view.pageRect(id: "entry"))
        func event(_ type: NSEvent.EventType, _ x: CGFloat) -> NSEvent {
            let point = view.convert(CGPoint(x: frame.minX + x, y: frame.minY + 10), to: nil)
            return NSEvent.mouseEvent(with: type, location: point, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: type == .leftMouseUp ? 0 : 1)!
        }
        view.mouseDown(with: event(.leftMouseDown, 20))
        view.mouseDragged(with: event(.leftMouseDragged, 60))
        view.mouseDragged(with: event(.leftMouseDragged, 260))
        view.mouseUp(with: event(.leftMouseUp, 260))
        view.mouseDragged(with: event(.leftMouseDragged, 90))
        let drags = edits(view).filter { $0["kind"]?.text == "drag" }
        XCTAssertEqual(drags.map { $0["x"]?.asDouble ?? -1 }, [60, 260])
        XCTAssertEqual(log(view).first, "click")
    }

    func testThePointerIsAnIBeamOverTheEntry() throws {
        let (_, view) = try make()
        let point = try XCTUnwrap(view.pageRect(id: "entry")).origin
        var over = view.session.handle?.observe([.string("cursor"), .double(point.x + 30), .double(point.y + 10), .bool(false), .bool(false), .null, .bool(false), .bool(false), .bool(false)])
        var outside = view.session.handle?.observe([.string("cursor"), .double(2), .double(2), .bool(false), .bool(false), .null, .bool(false), .bool(false), .bool(false)])
        XCTAssertEqual(over?.text(), "iBeam")
        XCTAssertNil(outside?.text().flatMap(LoomHostCursor.named))
    }

    func testRemovingTheEntryDropsItsFocus() throws {
        let doc = try LoomCompiler.compile("""
        state shown = true
        state edits = []
        VStack { if shown { KeyEntry(text: "1", selection: [1, 1]).frame(width: 100, height: 30).id("entry").onChange { edits = edits + [newValue] } } }
        """)
        let view = openPage(document: doc, frame: NSRect(x: 0, y: 0, width: 300, height: 100))
        let window = makeWindow(view)
        defer { window.close() }
        view.updateNow()
        XCTAssertTrue(view.focusField(id: "entry"))
        XCTAssertTrue(view.focusedFieldId == "entry")
        view.runtime.set("shown", .bool(false))
        view.updateNow()
        XCTAssertFalse(window.firstResponder === view && view.isEditable)
        XCTAssertFalse(view.focusedFieldId == "entry")
    }
}
