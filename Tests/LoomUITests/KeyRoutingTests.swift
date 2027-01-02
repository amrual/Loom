import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class KeyRoutingTests: XCTestCase {
    func make(_ source: String, width: CGFloat = 400, height: CGFloat = 600) throws -> LoomMacPageView {
        return try rendered(source, width: width, height: height)
    }

    func slot(_ view: LoomMacPageView, _ name: String) -> Value {
        view.runtime.value(of: name) ?? .null
    }

    func field(_ view: LoomMacPageView, _ name: String, _ key: String) -> Double? {
        guard case let .record(r) = slot(view, name) else { return nil }
        return r[key]?.asDouble
    }

    let keys = """
    state log = []
    state index = 0
    VStack { Text("\\(index)").id("index") }
    on key(name, mods) { log.append(count(mods) > 0 ? name + "+" + mods[0] : name); if name == "right" { index += 1 } }
    """

    func testKeysReachTheDocument() throws {
        let view = try make(keys)
        view.routesKeys = true
        for name in ["right", "left", "escape", "pageup", "pagedown", "home", "end", "shift+up", "cmd+down"] {
            XCTAssertTrue(view.automationKey(name), name)
        }
        view.updateNow()
        XCTAssertEqual(slot(view, "log"), .list(["right", "left", "escape", "pageUp", "pageDown", "home", "end", "up+shift", "down+cmd"].map { .string($0) }))
        XCTAssertEqual(slot(view, "index").asInt, 1)
    }

    func testKeysStayWithTheHostUnlessItTurnsRoutingOn() throws {
        let view = try make(keys)
        XCTAssertFalse(view.routesKeys)
        XCTAssertTrue(view.automationKey("right"))
        view.updateNow()
        XCTAssertEqual(slot(view, "index").asInt, 0)
    }

    func testFocusedSliderKeepsArrows() throws {
        let view = try make("""
        state v = 0.5
        state log = []
        VStack { Slider(value: $v).frame(width: 200).id("slider") }
        on key(name) { log.append(name) }
        """)
        view.routesKeys = true
        view.focus(try XCTUnwrap(view.element(id: "slider")))
        XCTAssertTrue(view.automationKey("right"))
        XCTAssertTrue(view.automationKey("up"))
        view.updateNow()
        XCTAssertEqual(slot(view, "log"), .list([.string("up")]))
        XCTAssertGreaterThan(slot(view, "v").asDouble ?? 0, 0.5)
    }

    func testFocusedStepSliderKeepsArrows() throws {
        let view = try make("""
        state v = 0
        state log = []
        VStack { StepSlider(value: v, steps: ["A", "B", "C"]).fillWidth().onChange { v = newValue }.id("slider") }
        on key(name) { log.append(name) }
        """)
        view.routesKeys = true
        view.focus(try XCTUnwrap(view.element(id: "slider")))
        XCTAssertTrue(view.automationKey("right"))
        view.updateNow()
        XCTAssertEqual(slot(view, "v"), .int(1))
        XCTAssertTrue(view.automationKey("left"))
        XCTAssertTrue(view.automationKey("up"))
        view.updateNow()
        XCTAssertEqual(slot(view, "v"), .int(0))
        XCTAssertEqual(slot(view, "log"), .list([.string("up")]))
    }

    func testFocusedStepSliderKeepsRoutedGameArrows() throws {
        let view = try make("""
        state v = 0
        state log = []
        VStack { StepSlider(value: v, steps: ["A", "B", "C"]).fillWidth().onChange { v = newValue }.id("slider") }
        on key(name) { log.append(name) }
        """)
        view.focus(try XCTUnwrap(view.element(id: "slider")))
        let right = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil,
                                                   characters: "\u{f703}", charactersIgnoringModifiers: "\u{f703}", isARepeat: false, keyCode: 124))
        view.routeGameKey(right, down: true)
        view.updateNow()
        XCTAssertEqual(slot(view, "v"), .int(1))
        XCTAssertEqual(slot(view, "log"), .list([]))
    }

    func testRoutedGameKeysReportAutoRepeat() throws {
        let view = try make("""
        state presses = 0
        state repeats = 0
        VStack { Text("game") }
        on key(name, mods, repeated) { if repeated { repeats += 1 } else { presses += 1 } }
        """)
        for repeated in [false, true] {
            let right = try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: 0, context: nil,
                                                       characters: "\u{f703}", charactersIgnoringModifiers: "\u{f703}", isARepeat: repeated, keyCode: 124))
            view.routeGameKey(right, down: true)
        }
        view.updateNow()
        XCTAssertEqual(slot(view, "presses"), .int(1))
        XCTAssertEqual(slot(view, "repeats"), .int(1))
    }

    func testTabActivatesOnlyTheChosenViewThatFitsAlternative() throws {
        let view = try make("""
        state activated = []
        VStack {
            ViewThatFits {
                Group {
                    Button("Wide") { activated.append("wide") }.frame(minWidth: 480)
                    Button("Narrow") { activated.append("narrow") }
                }
            }
            Button("Next") { activated.append("next") }
        }
        """, width: 400)

        for key in ["tab", "return", "tab", "return", "shift+tab", "space"] {
            XCTAssertTrue(view.automationKey(key), key)
        }
        view.updateNow()
        XCTAssertEqual(slot(view, "activated"), .list([.string("narrow"), .string("next"), .string("narrow")]))
    }

    func testResizingReleasesFocusOnlyWhenTheAlternativeChanges() throws {
        let document = try LoomCompiler.compile("""
        state log = []
        ViewThatFits {
            Group {
                HStack { Button("Wide") { log.append("wide") } }.frame(minWidth: 480)
                Button("Narrow") { log.append("narrow") }
            }
        }
        on key(name) { log.append(name) }
        """)
        for ink in [false, true] {
            let view = openPage(document: document, frame: NSRect(x: 0, y: 0, width: 600, height: 600), trust: .app, usesContextInk: ink)
            view.updateNow()
            view.routesKeys = true
            XCTAssertTrue(view.automationKey("tab"))
            view.setFrameSize(CGSize(width: 520, height: 600))
            view.updateNow()
            XCTAssertTrue(view.automationKey("return"))

            view.setFrameSize(CGSize(width: 400, height: 600))
            view.updateNow()
            XCTAssertNil(view.session.handle?.observe([.string("tabRing")]))
            XCTAssertTrue(view.accessibilityChildren()?.compactMap { $0 as? LoomAccessibilityElement }.allSatisfy { !$0.isAccessibilityFocused() } == true)
            for key in ["return", "tab", "space"] {
                XCTAssertTrue(view.automationKey(key), key)
            }
            XCTAssertEqual(slot(view, "log"), .list([.string("wide"), .string("return"), .string("narrow")]))
        }
    }

    func testDismissingTheFocusedButtonReleasesFocus() throws {
        let view = try make("""
        state shown = true
        state log = []
        VStack {
            if shown {
                HStack { Button("Dismiss") { log.append("dismiss"); shown = false } }
            }
            Button("Next") { log.append("next") }
        }
        on key(name) { log.append(name) }
        """)
        view.routesKeys = true
        XCTAssertTrue(view.automationKey("tab"))
        XCTAssertTrue(view.automationKey("space"))
        view.updateNow()
        XCTAssertNil(view.session.handle?.observe([.string("tabRing")]))
        XCTAssertTrue(view.accessibilityChildren()?.compactMap { $0 as? LoomAccessibilityElement }.allSatisfy { !$0.isAccessibilityFocused() } == true)

        XCTAssertTrue(view.automationKey("return"))
        XCTAssertTrue(view.automationKey("tab"))
        XCTAssertTrue(view.automationKey("space"))
        view.updateNow()
        XCTAssertEqual(slot(view, "log"), .list([.string("dismiss"), .string("return"), .string("next")]))
    }

    func testHidingTheFocusedButtonReleasesFocus() throws {
        for hidden in ["Button(\"Send\") { sent += 1; done = true }.hidden(done)", "HStack { Button(\"Send\") { sent += 1; done = true } }.hidden(done)"] {
            let view = try make("""
            state sent = 0
            state done = false
            VStack { \(hidden); Button("Next") { } }
            """)
            XCTAssertTrue(view.automationKey("tab"))
            XCTAssertTrue(view.automationKey("space"))
            view.updateNow()
            XCTAssertNil(view.session.handle?.observe([.string("tabRing")]), hidden)
            XCTAssertTrue(view.automationKey("space"))
            view.updateNow()
            XCTAssertEqual(slot(view, "sent"), .int(1), hidden)
        }
    }
}

final class ShortcutKeyRoutingTests: XCTestCase {
    private var marks: [Bool] = []

    private func make(_ source: String) throws -> (NSWindow, LoomMacPageView) {
        let libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "Test probe.", functions: [
            LoomFunction("mark", ["name"], parameterTypes: ["string"], kind: .action, access: .user, summary: "Records whether a direct input is being handled.")
        ])])
        weak var holder: LoomMacPageView?
        libraries.implementAction("probe.mark") { [weak self] _, _ in self?.marks.append(holder?.runtime.isHandlingDirectInput == true) }
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = libraries
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 400, height: 200))
        addTeardownBlock { window.close() }
        let view = openPage(document: try LoomCompiler.compile(source, libraries: libraries), context: context,
                            frame: NSRect(x: 0, y: 0, width: 400, height: 200), trust: .user)
        holder = view
        window.contentView = view
        view.updateNow()
        return (window, view)
    }

    private func slot(_ view: LoomMacPageView, _ name: String) -> Value { view.runtime.value(of: name) ?? .null }

    private let shortcuts = """
    import probe
    state log = []
    VStack { Button("A") { }.id("a") }
    on key(name, mods) { log.append(count(mods) > 0 ? name + "+" + mods[0] : name); probe.mark(name) }
    """

    func testShortcutKeysNeedTheirOwnSwitch() throws {
        let (_, view) = try make(shortcuts)
        view.routesKeys = true
        XCTAssertTrue(view.automationKey("ctrl+k"))
        XCTAssertTrue(view.automationKey("tab"))
        view.updateNow()
        XCTAssertEqual(slot(view, "log"), .list([]))
        XCTAssertEqual(marks, [])

        view.routesShortcutKeys = true
        _ = view.automationKey("escape")
        for name in ["ctrl+k", "cmd+l", "ctrl+1", "tab", "shift+tab", "option+k", "k"] { XCTAssertTrue(view.automationKey(name), name) }
        view.updateNow()
        XCTAssertEqual(slot(view, "log"), .list(["k+ctrl", "l+cmd", "1+ctrl", "tab", "tab+shift"].map { .string($0) }))
        XCTAssertEqual(marks, [true, true, true, true, true], "a real key press is a direct input")
    }

    private let prompt = """
    import probe
    state cmd = ""
    state log = []
    state submitted = 0
    VStack { TextField("Command", text: $cmd).frame(width: 200, height: 22).id("prompt").onTap { submitted += 1; probe.mark("return") } }
    on fieldKey(name, id, send, mods) { log.append(name + ":" + id); probe.mark(name) }
    """

    func testFieldKeysReachTheDocumentOnlyWithTheSwitch() throws {
        let (_, view) = try make(prompt)
        XCTAssertTrue(view.focusField(id: "prompt"))
        view.routesKeys = true
        XCTAssertFalse(view.command(NSStringFromSelector(#selector(NSResponder.moveUp(_:)))) { nil })
        XCTAssertFalse(view.command(NSStringFromSelector(#selector(NSResponder.insertTab(_:)))) { nil })
        view.updateNow()
        XCTAssertEqual(slot(view, "log"), .list([]))

        view.routesShortcutKeys = true
        for selector in [#selector(NSResponder.moveUp(_:)), #selector(NSResponder.moveDown(_:)), #selector(NSResponder.insertTab(_:)),
                         #selector(NSResponder.insertBacktab(_:)), #selector(NSResponder.cancelOperation(_:))] {
            XCTAssertTrue(view.command(NSStringFromSelector(selector)) { nil }, "\(selector)")
        }
        XCTAssertFalse(view.command(NSStringFromSelector(#selector(NSResponder.moveLeft(_:)))) { nil }, "editing keys stay with the field")
        XCTAssertTrue(view.command(NSStringFromSelector(#selector(NSResponder.insertNewline(_:)))) { nil })
        view.updateNow()
        XCTAssertEqual(slot(view, "log"), .list(["up:prompt", "down:prompt", "tab:prompt", "tab:prompt", "escape:prompt"].map { .string($0) }))
        XCTAssertEqual(slot(view, "submitted").asInt, 1)
        XCTAssertEqual(marks, [false, false, false, false, false, false], "commands without a real key event are not direct input")
    }

    func testFieldKeyEditsShowInTheFocusedField() throws {
        let (window, view) = try make("""
        state line = "li"
        VStack { TextField("Command", text: $line).frame(width: 200, height: 22).id("prompt") }
        on fieldKey(name, id) { if name == "up" { line = "history" } else { line = line + " status" } }
        """)
        view.routesShortcutKeys = true
        XCTAssertTrue(view.focusField(id: "prompt"))
        XCTAssertTrue(window.firstResponder === view)
        view.doCommand(by: #selector(NSResponder.moveUp(_:)))
        var history = view.editing?.body
        XCTAssertEqual(history?.text(), "history")
        view.doCommand(by: #selector(NSResponder.insertTab(_:)))
        var completed = view.editing?.body
        XCTAssertEqual(completed?.text(), "history status")
        XCTAssertEqual(view.selectedRange(), NSRange(location: 14, length: 0))
        view.insertText("!", replacementRange: view.selectedRange())
        XCTAssertEqual(slot(view, "line"), .string("history status!"))
    }

    func testLaterStateChangesShowInTheFocusedField() throws {
        let (window, view) = try make("""
        state line = "li"
        VStack { TextField("Command", text: $line).frame(width: 200, height: 22).id("prompt") }
        """)
        XCTAssertTrue(view.focusField(id: "prompt"))
        XCTAssertTrue(window.firstResponder === view)
        view.insertText("st", replacementRange: NSRange(location: 2, length: 0))
        view.updateNow()
        view.runtime.set("line", .string(""))
        view.updateNow()
        var cleared = view.editing?.body
        XCTAssertEqual(cleared?.text(), "")
        view.insertText("!", replacementRange: view.selectedRange())
        XCTAssertEqual(slot(view, "line"), .string("!"))
    }

    func testFormattedEditsKeepTheCaretAfterTheSameDigit() throws {
        let (window, view) = try make("""
        state phone = "917 123"
        state removed = 0
        func digits(value) = fromCodepoints(filter(codepoints(value), point => point >= 48 && point < 58))
        VStack {
            TextField("Phone", text: $phone).frame(width: 200, height: 22).id("prompt")
                .onChange { phone = substring(digits(newValue), 0, 3) + " " + substring(digits(newValue), 3) }
                .onRemove { removed += 1 }
        }
        """)
        XCTAssertTrue(view.focusField(id: "prompt"))
        XCTAssertTrue(window.firstResponder === view)
        view.insertText("5", replacementRange: NSRange(location: 1, length: 0))
        var inserted = view.editing?.body
        XCTAssertEqual(inserted?.text(), "951 7123")
        XCTAssertEqual(view.selectedRange(), NSRange(location: 2, length: 0))
        view.updateNow()
        var flushed = view.editing?.body
        XCTAssertEqual(flushed?.text(), "951 7123")
        view.doCommand(by: #selector(NSResponder.moveToEndOfLine(_:)))
        view.insertText("4", replacementRange: view.selectedRange())
        var appended = view.editing?.body
        XCTAssertEqual(appended?.text(), "951 71234")
        XCTAssertEqual(view.selectedRange(), NSRange(location: 9, length: 0))
        XCTAssertEqual(slot(view, "removed"), .int(0))
        XCTAssertTrue(window.makeFirstResponder(nil))
        XCTAssertTrue(view.focusField(id: "prompt"))
        XCTAssertEqual(view.selectedRange(), NSRange(location: 9, length: 0), "focusing a field selects nothing")
        view.textFieldInset = 0
        view.runtime.set("phone", .string(""))
        view.updateNow()
        XCTAssertEqual(view.pageRect(id: "prompt")?.width, 200)
        view.doCommand(by: #selector(NSResponder.deleteBackward(_:)))
        XCTAssertEqual(slot(view, "removed"), .int(1))
    }

    func testShortcutNamesComeFromTheKeyEvent() throws {
        func event(_ characters: String, _ flags: NSEvent.ModifierFlags, code: UInt16 = 40) -> NSEvent {
            NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: flags, timestamp: 0, windowNumber: 0, context: nil,
                             characters: characters, charactersIgnoringModifiers: characters, isARepeat: false, keyCode: code)!
        }
        let deleteToEnd = LoomFieldCommand.read(NSStringFromSelector(#selector(NSResponder.deleteToEndOfParagraph(_:)))).key
        XCTAssertEqual(deleteToEnd ?? event("k", .control).shortcutName, "k")
        XCTAssertEqual(LoomFieldCommand.read("noop:").key ?? event("l", .command, code: 37).shortcutName, "l")
        XCTAssertNil(deleteToEnd ?? event("k", .option).shortcutName)
        XCTAssertNil(deleteToEnd)
        XCTAssertNil(LoomFieldCommand.read("noop:").key ?? event("é", .control).shortcutName)
        XCTAssertEqual(LoomFieldCommand.read(NSStringFromSelector(#selector(NSResponder.complete(_:)))).key ?? event("\u{1b}", [], code: 53).shortcutName, "escape")
    }

    func testSecretFieldsNeverRouteKeys() throws {
        let (_, view) = try make("""
        import probe
        state log = []
        VStack { TextField("Password").secure(true).secretField("password").frame(width: 200, height: 22).id("password") }
        on fieldKey(name, id) { log.append(name) }
        """)
        view.routesKeys = true
        view.routesShortcutKeys = true
        XCTAssertTrue(view.focusField(id: "password"))
        XCTAssertFalse(view.command(NSStringFromSelector(#selector(NSResponder.moveUp(_:)))) { nil })
        view.updateNow()
        XCTAssertEqual(slot(view, "log"), .list([]))
    }

    func testKeysTypedIntoSearchAndTokenFieldsReachTheDocument() throws {
        let (window, view) = try make("""
        state query = ""
        state name = ""
        state log = []
        VStack { SearchField("Search", text: $query).id("search"); TokenField("Add", text: $name, tokens: []).id("tokens") }
        on fieldKey(name, id) { log.append(name + ":" + id) }
        """)
        func press(_ id: String) throws {
            XCTAssertTrue(view.focusField(id: id))
            XCTAssertTrue(window.firstResponder === view)
            for selector in [#selector(NSResponder.moveUp(_:)), #selector(NSResponder.moveDown(_:)), #selector(NSResponder.insertTab(_:)), #selector(NSResponder.moveLeft(_:))] {
                view.doCommand(by: selector)
            }
            view.updateNow()
        }
        try press("search")
        try press("tokens")
        XCTAssertEqual(slot(view, "log"), .list([]))
        view.routesShortcutKeys = true
        try press("search")
        try press("tokens")
        XCTAssertEqual(slot(view, "log"), .list(["up:search", "down:search", "tab:search", "up:tokens", "down:tokens", "tab:tokens"].map { .string($0) }))
    }
}
