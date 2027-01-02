import AppKit
import XCTest
import LoomApp
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomCoreAnimationCA
@_spi(LoomTools) @testable import LoomUI

final class MacPagePrivateInputTests: XCTestCase, PageEvents {
    func action(_ page: Page, name: String, arguments: [LoomApp.Value]) { told.append(name + arguments.map(\.text).joined()) }
    func call(_ page: Page, request: Request, library: String, function: String, arguments: [LoomApp.Value]) {}

    private final class Window: NSWindow {
        var hasKeys = true
        override var isKeyWindow: Bool { hasKeys }
        override var canBecomeKey: Bool { true }
    }

    private let current = NSRange(location: NSNotFound, length: 0)
    private var turns: [Bool] = [], told: [String] = []

    override func setUp() { LoomMacPageView.switchSecureEntry = { [unowned self] in turns.append($0) } }
    override func tearDown() {
        LoomMacPageView.switchSecureEntry = { _ in }
        LoomMacPageView.readsSensitive = { false }
    }

    private func open(_ source: String, context: LoomUIContext = LoomUIContext(theme: .light, localize: { $0 }), _ body: (LoomMacPageView, Window, Page) throws -> Void) throws {
        let document = try LoomCompiler.compile(source, libraries: context.libraries), frame = CGRect(x: 0, y: 0, width: 260, height: 160)
        var mounted: LoomMacPageView?
        let destination = Destination { page, _, values, _ in
            let host = LoomMacPageView(page: page, document: document, context: context, values: values, frame: frame, images: nil)
            try page.attach(host.session)
            mounted = host
        }
        let page = try LoomApp.open(document: "private", in: destination, values: [:], environment: .init(), events: self)
        let host = try XCTUnwrap(mounted)
        let window = Window(contentRect: frame, styleMask: .borderless, backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { page.close(); window.close() }
        host.apply(.init(), context: nil)
        host.layoutSubtreeIfNeeded()
        try body(host, window, page)
    }

    private func type(_ text: String, _ host: LoomMacPageView) {
        for letter in text { host.insertText(String(letter), replacementRange: current) }
        host.layoutSubtreeIfNeeded()
    }

    private let masked = """
        state pin = ""
        state shown = false
        VStack {
            TextField("Password", text: $pin).secure(!shown).frame(width: 200, height: 30).id("pin")
            TextField("Name").frame(width: 200, height: 30).id("name")
        }
        """

    func testSecureEntryLastsWhileAMaskedFieldHasTheKeys() throws {
        try open(masked) { host, window, page in
            XCTAssertTrue(host.focusField(id: "name", selectAll: false))
            XCTAssertEqual(turns, [])
            XCTAssertTrue(host.focusField(id: "pin", selectAll: false))
            XCTAssertEqual(turns, [true])
            type("12", host)
            XCTAssertTrue(host.focusField(id: "name", selectAll: false))
            XCTAssertEqual(turns, [true, false], "another field")
            XCTAssertTrue(host.focusField(id: "pin", selectAll: false))
            window.makeFirstResponder(nil)
            XCTAssertEqual(turns, [true, false, true, false], "blur")
            turns = []
            XCTAssertTrue(host.focusField(id: "pin", selectAll: false))
            window.hasKeys = false
            NotificationCenter.default.post(name: NSWindow.didResignKeyNotification, object: window)
            XCTAssertEqual(turns, [true, false], "another window")
            window.hasKeys = true
            NotificationCenter.default.post(name: NSWindow.didBecomeKeyNotification, object: window)
            XCTAssertEqual(turns, [true, false, true])
            window.hasKeys = false
            NotificationCenter.default.post(name: NSApplication.didResignActiveNotification, object: NSApp)
            XCTAssertEqual(turns, [true, false, true, false], "another app")
            window.hasKeys = true
            NotificationCenter.default.post(name: NSApplication.didBecomeActiveNotification, object: NSApp)
            turns = []
            host.session.set("shown", .bool(true))
            host.needsLayout = true
            host.layoutSubtreeIfNeeded()
            XCTAssertEqual(turns, [false], "letters shown")
            host.session.set("shown", .bool(false))
            host.needsLayout = true
            host.layoutSubtreeIfNeeded()
            XCTAssertEqual(turns, [false, true])
            page.close()
            XCTAssertEqual(turns, [false, true, false], "closed page")
        }
    }

    func testSecureEntryEndsWithTheView() throws {
        try open(masked) { host, window, _ in
            XCTAssertTrue(host.focusField(id: "pin", selectAll: false))
            window.contentView = NSView()
            XCTAssertEqual(turns, [true, false])
        }
    }

    func testOnlyRomanKeyboardsTypeAPassword() throws {
        try open(masked) { host, _, _ in
            XCTAssertTrue(host.focusField(id: "pin", selectAll: false))
            XCTAssertEqual(host.inputContext?.allowedInputSourceLocales, [NSAllRomanInputSourcesLocaleIdentifier])
            XCTAssertTrue(host.focusField(id: "name", selectAll: false))
            XCTAssertNil(host.inputContext?.allowedInputSourceLocales)
        }
    }

    func testAFieldOfANameTellsTheSystemSoWhileItHasTheKeys() throws {
        guard #available(macOS 11.0, *) else { return }
        let source = """
            state name = ""
            state note = ""
            VStack {
                TextField("Name", text: $name).contentType("username").id("name")
                TextField("Note", text: $note).id("note")
            }
            """
        try open(source) { host, window, _ in
            XCTAssertNil(host.contentType)
            XCTAssertTrue(host.focusField(id: "name", selectAll: false))
            XCTAssertEqual(host.contentType, .username)
            XCTAssertTrue(host.focusField(id: "note", selectAll: false))
            XCTAssertNil(host.contentType)
            XCTAssertTrue(host.focusField(id: "name", selectAll: false))
            window.makeFirstResponder(nil)
            XCTAssertNil(host.contentType)
        }
    }

    func testACodeFieldTakesTheDigits() throws {
        try open(#"CodeField(count: 4).secretField("pin").frame(width: 204, height: 40).id("code")"#) { host, _, _ in
            XCTAssertTrue(host.focusField(id: "code", selectAll: false))
            XCTAssertTrue(host.isEditable)
            type("12", host)
            var typed = host.session.handle?.observe([.string("secretField"), .string("pin")])
            XCTAssertEqual(typed?.text(), "12")
            XCTAssertEqual(turns, [])
            host.keyDown(with: try XCTUnwrap(NSEvent.keyEvent(with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: host.window?.windowNumber ?? 0, context: nil, characters: "3", charactersIgnoringModifiers: "3", isARepeat: false, keyCode: 20)))
            typed = host.session.handle?.observe([.string("secretField"), .string("pin")])
            XCTAssertEqual(typed?.text(), "123")
        }
    }

    func testNamedFieldsAreDrawnBehindACaptureMask() throws {
        try open("""
            VStack {
                TextField("Password").secretField("pin").frame(width: 200, height: 30)
                CodeField(count: 4).secretField("code").frame(width: 204, height: 40)
                Text("Public")
            }
            """) { host, _, _ in
            func guarded(_ layer: CALayer) -> [CALayer] {
                NSStringFromClass(Swift.type(of: layer)).hasSuffix("LoomProtectedLayer") ? [layer] : (layer.sublayers ?? []).flatMap(guarded)
            }
            let layers = guarded(try XCTUnwrap(host.layer))
            XCTAssertEqual(layers.count, 2)
            for layer in layers {
                if layer.mask == nil { XCTAssertTrue(layer.isHidden, "nothing is shown before the mask stands") }
                let end = Date(timeIntervalSinceNow: 5)
                while !(layer.mask is LoomCaptureMask), Date() < end { RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.01)) }
                XCTAssertFalse(layer.isHidden)
                XCTAssertEqual((layer.mask as? LoomCaptureMask)?.preventsCapture, true)
                XCTAssertEqual(layer.mask?.frame, layer.bounds)
            }
        }
    }

    private func typed(_ host: LoomMacPageView, _ name: String) -> String? {
        var reply = host.session.handle?.observe([.string("secretField"), .string(name)])
        return reply?.text()
    }

    private func everything(_ host: LoomMacPageView) -> String {
        host.session.document.state.map { host.session.value(of: $0.name)?.text ?? "" }.joined(separator: " ")
    }

    func testTheHostAloneGetsTheTextOfANamedField() throws {
        for (field, text) in [(#"TextField("Password").secure()"#, "hunter2"), ("CodeField(count: 4)", "1234")] {
            try open("""
                state told = []
                state sent = 0
                state shown = true
                VStack {
                    if shown { \(field).secretField("pin").frame(width: 204, height: 40).id("field").onChange { told = told + [newValue] }.onTap { sent = sent + 1; emit("sent") } }
                    TextField("Name").id("name")
                }
                """) { host, window, page in
                let secret = LoomSecretField()
                var attached = 0
                told = []
                secret.onAttach = { attached += 1 }
                secret.onSubmit = { [unowned self] in told.append($0) }
                (host as any LoomSecretFieldHost).bindSecretField("pin", secret)
                XCTAssertTrue(host.secretField("pin") === secret)
                XCTAssertEqual(attached, 1)
                XCTAssertTrue(secret.focus())
                XCTAssertTrue(window.firstResponder === host)
                type(text, host)
                XCTAssertEqual(secret.text, text)
                if field.hasPrefix("TextField") { host.doCommand(by: #selector(NSResponder.insertNewline(_:))) }
                XCTAssertEqual(told, [text, "sent"], "the host is told before the action")
                XCTAssertEqual(host.session.value(of: "sent"), .int(1))
                XCTAssertFalse(everything(host).contains(text), field)
                secret.submit()
                XCTAssertEqual(told, [text, "sent", text, "sent"])
                secret.clear()
                host.layoutSubtreeIfNeeded()
                XCTAssertEqual(secret.text, "")
                secret.set(text)
                XCTAssertEqual(typed(host, "pin"), text)
                host.session.set("shown", .bool(false))
                host.needsLayout = true
                host.layoutSubtreeIfNeeded()
                XCTAssertFalse(secret.isAttached)
                host.session.set("shown", .bool(true))
                host.needsLayout = true
                host.layoutSubtreeIfNeeded()
                XCTAssertTrue(secret.isAttached)
                XCTAssertEqual(secret.text, "", "a field that went away comes back empty")
                secret.set(text)
                page.close()
                XCTAssertFalse(secret.isAttached)
                XCTAssertEqual(secret.text, "")
                XCTAssertNil(typed(host, "pin"))
            }
        }
    }

    func testVoiceOverHearsASecureFieldWithoutItsText() throws {
        func spoken(_ host: LoomMacPageView) -> [LoomAccessibilityElement] { (host.accessibilityChildren() ?? []).compactMap { $0 as? LoomAccessibilityElement } }
        for (field, text, needsVoiceOver) in [(#"TextField("Pass", text: $pin).secure()"#, "hunter2", false), (#"TextField("Pass").secretField("pin")"#, "hunter2", true),
                                              (#"CodeField(count: 4).secretField("pin").accessibilityLabel("Pass")"#, "12", true)] {
            LoomMacPageView.readsSensitive = { false }
            try open("state pin = \"\"\nVStack { Text(\"Title\"); \(field).frame(width: 204, height: 40).id(\"field\") }") { host, _, _ in
                XCTAssertTrue(host.focusField(id: "field", selectAll: false))
                type(text, host)
                XCTAssertEqual(spoken(host).count, needsVoiceOver ? 1 : 2, field)
                LoomMacPageView.readsSensitive = { true }
                let heard = try XCTUnwrap(spoken(host).last)
                XCTAssertEqual(heard.accessibilityLabel(), "Pass")
                XCTAssertEqual(heard.accessibilityRole(), field.hasPrefix("CodeField") ? .group : .textField)
                XCTAssertEqual(heard.accessibilitySubrole(), field.hasPrefix("CodeField") ? nil : .secureTextField, field)
                XCTAssertNil(heard.accessibilityValue())
                XCTAssertTrue(host.accessibilityFocusedUIElement as AnyObject === heard, field)
                XCTAssertNil(host.selectedPageText)
                LoomMacPageView.readsSensitive = { false }
                if needsVoiceOver { XCTAssertNil(heard.accessibilityLabel(), "nothing is told once the reader is off") }
            }
        }
    }

    func testNothingTakesTheTextOutOfAPrivateField() throws {
        for field in [#"TextField("Pass", text: $pin)"#, #"TextField("Pass", text: $pin).secure()"#, #"TextField("Pass").secretField("pin")"#, #"CodeField(count: 4).secretField("pin")"#] {
            let isOpen = !field.contains("sec")
            try open("state pin = \"\"\nVStack { \(field).frame(width: 204, height: 40).id(\"field\") }") { host, window, _ in
                XCTAssertTrue(host.focusField(id: "field", selectAll: false))
                type("123", host)
                host.selectAll(nil)
                if field.hasPrefix("Text") { XCTAssertEqual(host.selectedRange(), NSRange(location: 0, length: 3), field) }
                let press = try XCTUnwrap(NSEvent.mouseEvent(with: .rightMouseDown, location: host.convert(CGPoint(x: host.bounds.midX - 60, y: host.bounds.midY), to: nil), modifierFlags: [], timestamp: 1,
                                                             windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
                let offered = Set((host.menu(for: press)?.items ?? []).compactMap { $0.action.map(NSStringFromSelector) })
                XCTAssertEqual(offered.isDisjoint(with: ["copy:", "cut:"]), !isOpen, "\(field) \(offered)")
                if !isOpen { XCTAssertTrue(offered.isSubset(of: ["paste:", "selectAll:", "delete:", "undo:", "redo:"]), "\(field) \(offered)") }
                if isOpen {
                    XCTAssertTrue(host.validateUserInterfaceItem(NSMenuItem(title: "", action: Selector("copy:"), keyEquivalent: "")))
                    XCTAssertTrue(host.validateUserInterfaceItem(NSMenuItem(title: "", action: Selector("cut:"), keyEquivalent: "")))
                    XCTAssertEqual(host.attributedSubstring(forProposedRange: NSRange(location: 0, length: 3), actualRange: nil)?.string, "123")
                    return
                }
                let saved = LoomHostPasteboard.text
                for name in ["copy:", "cut:", "startSpeaking:", "startDictation:", "checkSpelling:", "showGuessPanel:", "performTextFinderAction:", "toggleAutomaticTextCompletion:", "lookUpInDictionary:"] {
                    let item = NSMenuItem(title: "", action: Selector(name), keyEquivalent: "")
                    XCTAssertFalse(host.validateUserInterfaceItem(item), "\(name) \(field)")
                    host.doCommand(by: Selector(name))
                }
                XCTAssertEqual(LoomHostPasteboard.text, saved)
                XCTAssertNil(host.validRequestor(forSendType: .string, returnType: nil), field)
                XCTAssertNil(host.attributedSubstring(forProposedRange: NSRange(location: 0, length: 3), actualRange: nil), field)
                XCTAssertNil(host.selectedPageText)
            }
        }
    }

    private func strings(_ layer: CALayer) -> [String] {
        (((layer as? CATextLayer)?.string as? String).map { [$0] } ?? []) + (layer.sublayers ?? []).flatMap(strings)
    }

    func testACaretStandsBetweenTheDots() throws {
        for (field, isMasked) in [(#"TextField("Pass", text: $pin).secure()"#, true), (#"TextField("Pass").secure().secretField("pin")"#, true), (#"TextField("Pass").secretField("pin")"#, false)] {
            var places: [[CGFloat]] = []
            for text in ["WWWW", "iiii", "👩‍👩‍👧iii"] {
                let starts = isMasked ? Array(0 ... 4) : text.indices.map { text.utf16.distance(from: text.startIndex, to: $0) } + [text.utf16.count]
                try open("state pin = \"\"\nVStack { \(field).frame(width: 200, height: 30).id(\"field\") }") { host, window, _ in
                    XCTAssertTrue(host.focusField(id: "field", selectAll: false))
                    type(text, host)
                    func rect(_ units: NSRange) -> CGRect { host.convert(window.convertFromScreen(host.firstRect(forCharacterRange: units, actualRange: nil)), from: nil) }
                    let letters = (0 ..< 4).map { rect(NSRange(location: starts[$0], length: starts[$0 + 1] - starts[$0])) }
                    XCTAssertTrue(letters.allSatisfy { $0.width > 1 && $0.height > 1 }, field)
                    places.append(letters.map(\.minX))
                    let place = host.convert(CGPoint(x: letters[1].maxX, y: letters[1].midY), to: nil)
                    for (kind, press) in [(NSEvent.EventType.leftMouseDown, host.mouseDown), (.leftMouseUp, host.mouseUp)] {
                        press(try XCTUnwrap(NSEvent.mouseEvent(with: kind, location: place, modifierFlags: [], timestamp: 1, windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 1, pressure: 1)))
                    }
                    XCTAssertEqual(host.selectedRange(), NSRange(location: starts[2], length: 0), field)
                }
            }
            XCTAssertEqual(places[0] == places[1] && places[0] == places[2], isMasked, field)
        }
    }

    func testNoPictureShowsTheLetters() throws {
        func picture(_ field: String, _ text: String) throws -> Data? {
            var found: Data?
            try open("state pin = \"\"\nVStack { \(field).frame(width: 200, height: 30).id(\"field\") }") { host, window, _ in
                XCTAssertTrue(host.focusField(id: "field", selectAll: false))
                type(text, host)
                window.makeFirstResponder(nil)
                host.layoutSubtreeIfNeeded()
                XCTAssertEqual(strings(try XCTUnwrap(host.layer)).contains(text), !field.contains("secure"), field)
                found = host.snapshot(id: "field", scale: 1)?.dataProvider?.data as Data?
            }
            return found
        }
        let plain = #"TextField("Pass", text: $pin)"#, masked = plain + ".secure()"
        XCTAssertNotEqual(try XCTUnwrap(picture(plain, "WWWW")), try picture(plain, "iiii"))
        XCTAssertEqual(try XCTUnwrap(picture(masked, "WWWW")), try picture(masked, "iiii"))
        XCTAssertNil(try picture(#"TextField("Pass").secretField("pin")"#, "WWWW"), "a named field gives no picture at all")
    }

    func testNoSharedTextKeepsTheLetters() throws {
        for (field, keeps) in [(#"TextField("Pass", text: $pin)"#, true), (#"TextField("Pass", text: $pin).secure()"#, false), (#"TextField("Pass").secretField("pin")"#, false)] {
            try open("state pin = \"\"\nVStack { \(field).frame(width: 200, height: 30).id(\"field\") }") { host, _, _ in
                XCTAssertTrue(host.focusField(id: "field", selectAll: false))
                type("W", host)
                let before = LoomSharedTextBoxes.shared.count
                type(keeps ? "Qxz" : "Zqj", host)
                XCTAssertEqual(LoomSharedTextBoxes.shared.count > before, keeps, field)
            }
        }
    }

    func testALimitTellsNothingOfTheText() throws {
        for field in [#"TextField("Pass", text: $pin).secure()"#, #"TextField("Pass").secure().secretField("pin")"#, #"TextField("Pass").secretField("pin")"#] {
            told = []
            try open("state pin = \"\"\nstate cuts = 0\nVStack { \(field).limit(4).submitKey(\"command\").onLimit { cuts = cuts + 1; emit(\"cut\") }.onTap { emit(\"sent\") }.frame(width: 204, height: 40).id(\"field\") }") { host, _, _ in
                let isNamed = field.contains("secretField")
                XCTAssertTrue(host.focusField(id: "field", selectAll: false))
                type("a👍🏽", host)
                XCTAssertEqual(isNamed ? typed(host, "pin") : host.session.value(of: "pin")?.text, "a", field)
                type("bcde", host)
                XCTAssertEqual(isNamed ? typed(host, "pin") : host.session.value(of: "pin")?.text, "abcd", field)
                XCTAssertEqual(host.session.value(of: "cuts"), .int(2), field)
                host.doCommand(by: #selector(NSResponder.insertNewline(_:)))
                XCTAssertEqual(told, ["cut", "cut", "sent"], field)
                if isNamed { XCTAssertFalse(everything(host).contains("abc"), field) }
            }
        }
    }

    func testAnAppFieldTellsOnlyItsHost() throws {
        final class Words: LoomSecretInput {
            let field = NSTextView(), changed: (LoomApp.Value) -> Void
            var onSubmit: ((String) -> Void)?
            var view: NSView { field }
            var responder: NSResponder? { field }
            init(_ changed: @escaping (LoomApp.Value) -> Void) { self.changed = changed }
            func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) { XCTAssertEqual(element.text, "") }
            func shake() {}
            var secretText: String { field.string }
            func setSecretText(_ text: String) { field.string = text; changed(.string(text)) }
            func submitSecretText() { onSubmit?(secretText) }
        }
        var made: [Words] = []
        var context = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.textField], makeNativeControl: { _, changed in
            made.append(Words(changed))
            return made.last
        })
        context.measureNativeControl = { _, width in CGSize(width: width, height: 40) }
        try open("""
            state changes = []
            state sent = 0
            state pasted = []
            on paste(id, text) { pasted = pasted + [text] }
            TextField("Word").rich(["plainGrowing": true]).secretField("auth.word").id("word").frame(width: 200, height: 40).onChange { changes = changes + [newValue] }.onTap { sent = sent + 1 }
            """, context: context) { host, window, _ in
            let secret = host.secretField("auth.word"), input = try XCTUnwrap(made.first)
            told = []
            secret.onSubmit = { [unowned self] in told.append($0) }
            XCTAssertTrue(secret.isAttached)
            XCTAssertTrue(secret.focus())
            XCTAssertTrue(window.firstResponder === input.field)
            XCTAssertTrue(host.paste("ability"))
            XCTAssertEqual(host.session.value(of: "pasted"), .list([.string("")]))
            secret.set("abandon")
            XCTAssertEqual(secret.text, "abandon")
            host.layoutSubtreeIfNeeded()
            XCTAssertTrue(LoomCaptureMask.blocks(try XCTUnwrap(input.field.layer)))
            secret.submit()
            XCTAssertEqual(told, ["abandon"])
            XCTAssertEqual(host.session.value(of: "sent"), .int(1))
            XCTAssertFalse(everything(host).contains("abandon"))
            XCTAssertNotEqual(host.session.value(of: "changes"), .list([]))
            XCTAssertNil(host.snapshot(id: "word", scale: 1))
        }
    }

    func testNeitherAPasteNorTheJournalNorAFlightTellsTheText() throws {
        for (field, isOpen) in [(#"TextField("Pass", text: $pin)"#, true), (#"TextField("Pass", text: $pin).secure()"#, false), (#"TextField("Pass").secretField("pin")"#, false), (#"CodeField(count: 7).secretField("pin")"#, false)] {
            let journal = LoomDiagnostics()
            var entries: [String] = []
            journal.onEntry = { entries.append("\($0.kind) \($0.name) \($0.arguments) \(String(describing: $0.value)) \(String(describing: $0.previous))") }
            try journal.withRecording {
                try open("""
                    state pin = ""
                    state pasted = []
                    state turns = 0
                    on paste(id, text) { pasted = pasted + [text] }
                    VStack { \(field).frame(width: 204, height: 40).id("field").onChange { turns = turns + 1 } }
                    """) { host, _, _ in
                    XCTAssertTrue(host.focusField(id: "field", selectAll: false))
                    type("8675309", host)
                    let isCode = field.hasPrefix("Code"), isNamed = field.contains("secretField")
                    XCTAssertEqual(host.paste("4815162342"), !isCode)
                    XCTAssertEqual(host.session.value(of: "pasted"), .list(isCode ? [] : [.string(isOpen ? "4815162342" : "")]), field)
                    XCTAssertEqual(host.attachmentLayers(id: "field").isEmpty, isNamed, field)
                    if !isNamed { host.session.set("pin", .string("8675309!")) }
                }
            }
            XCTAssertEqual(entries.isEmpty, field.hasPrefix("Code"), field)
            XCTAssertEqual(entries.contains { $0.contains("8675309") }, isOpen, field)
        }
    }

    private func press(_ name: String, _ host: LoomMacPageView, pasting text: String) {
        let board = LoomHostPasteboard.board
        LoomHostPasteboard.board = NSPasteboard(name: NSPasteboard.Name("loom.test.private.\(UUID().uuidString)"))
        defer { LoomHostPasteboard.board.releaseGlobally(); LoomHostPasteboard.board = board }
        LoomHostPasteboard.copy(text)
        XCTAssertEqual(LoomHostPasteboard.text, text, "the test's own pasteboard works")
        _ = host.tryToPerform(Selector(name), with: nil)
        host.layoutSubtreeIfNeeded()
    }

    func testACodeIsPastedWholeAndOnlyAWrongKeyBeeps() throws {
        let beep = LoomModalMorph.beep
        var beeps = 0
        LoomModalMorph.beep = { beeps += 1 }
        defer { LoomModalMorph.beep = beep }
        try open("""
            state changes = []
            CodeField(count: 5).secretField("code").frame(width: 204, height: 40).id("code").onChange { changes = changes + [newValue.kind] }.onTap { emit("sent") }
            """) { host, _, _ in
            let secret = host.secretField("code")
            secret.onSubmit = { [unowned self] in told.append($0) }
            XCTAssertTrue(secret.focus())
            for refused in ["123", "1234567", "letters"] {
                press("paste:", host, pasting: refused)
                XCTAssertEqual(secret.text, "", refused)
            }
            XCTAssertEqual(beeps, 0)
            type("7", host)
            XCTAssertEqual(beeps, 0)
            type("x", host)
            XCTAssertEqual(beeps, 1)
            XCTAssertEqual(secret.text, "7")
            told = []
            press("paste:", host, pasting: " 12-345 ")
            XCTAssertEqual(secret.text, "12345")
            XCTAssertEqual(told, ["12345", "sent"])
            XCTAssertEqual(host.session.value(of: "changes"), .list([.string("type"), .string("paste")]))
            XCTAssertFalse(everything(host).contains("12345"))
        }
    }

    func testSecureEntryFollowsTheAppAsAppKitSwitchesIt() throws {
        func switchApp(on: Bool, _ window: NSWindow) throws {
            let kind: NSEvent.EventSubtype = on ? .applicationActivated : .applicationDeactivated
            NSApp.sendEvent(try XCTUnwrap(NSEvent.otherEvent(with: .appKitDefined, location: .zero, modifierFlags: [], timestamp: ProcessInfo.processInfo.systemUptime,
                                                             windowNumber: window.windowNumber, context: nil, subtype: kind.rawValue, data1: 0, data2: 0)))
            RunLoop.main.run(until: Date(timeIntervalSinceNow: 0.05))
        }
        try open(masked) { host, window, _ in
            XCTAssertTrue(host.focusField(id: "pin", selectAll: false))
            XCTAssertEqual(turns, [true])
            var heard: [Notification.Name] = []
            let tokens = [NSApplication.didResignActiveNotification, NSApplication.didBecomeActiveNotification].map { name in
                NotificationCenter.default.addObserver(forName: name, object: NSApp, queue: nil) { _ in heard.append(name) }
            }
            defer { tokens.forEach(NotificationCenter.default.removeObserver) }
            try switchApp(on: true, window)
            window.hasKeys = false
            try switchApp(on: false, window)
            XCTAssertEqual(heard, [NSApplication.didBecomeActiveNotification, NSApplication.didResignActiveNotification])
            XCTAssertEqual(turns, [true, false])
            window.hasKeys = true
            try switchApp(on: true, window)
            XCTAssertEqual(turns, [true, false, true])
        }
    }

    func testAReloadForgetsThePrivateText() throws {
        let body = """
            VStack {
                TextField("Pass", text: $pin).secure().frame(width: 200, height: 30).id("pin")
                TextField("Named").secretField("named").frame(width: 200, height: 30).id("named")
                CodeField(count: 5).secretField("code").frame(width: 200, height: 40).id("code")
                TextField("Name", text: $name).frame(width: 200, height: 30).id("name")
            }
            """
        let state = "state pin = \"\"\nstate name = \"\"\n", old = try LoomCompiler.compile(state + body)
        let new = try LoomCompiler.compile(state + "state leak = \"\"\n" + body)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.platform.directPage = "private"
        let frame = CGRect(x: 0, y: 0, width: 260, height: 200)
        let app = LoomApplicationPage(id: "private", document: old, context: context, initialState: [:], frame: frame, trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView), window = Window(contentRect: frame, styleMask: .borderless, backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { app.page?.close(); window.close() }
        app.startSources()
        host.layoutSubtreeIfNeeded()
        let secrets = [host.secretField("named"), host.secretField("code")]
        for (id, text) in [("name", "Ann"), ("pin", "hunter2"), ("named", "swordfish"), ("code", "1234")] {
            XCTAssertTrue(host.focusField(id: id, selectAll: false))
            type(text, host)
        }
        XCTAssertEqual(secrets.map(\.text), ["swordfish", "1234"])
        XCTAssertEqual(app.value(of: "pin"), .string("hunter2"))
        app.reload(context: context, document: new)
        host.layoutSubtreeIfNeeded()
        XCTAssertTrue(app.platformView === host)
        XCTAssertEqual(host.session.document, new)
        XCTAssertEqual(app.value(of: "name"), .string("Ann"))
        XCTAssertEqual(app.value(of: "pin"), .string(""))
        XCTAssertEqual(secrets.map(\.text), ["", ""])
        XCTAssertEqual([typed(host, "named"), typed(host, "code")], ["", ""])
        XCTAssertFalse(host.holdsSecureEntry)
    }

    func testAnActionReadsTheTextAndNeverTakesAMissingFieldForAnEmptyOne() throws {
        var context = LoomUIContext(theme: .light, localize: { $0 }), heard: [String?] = []
        let library = LoomLibrary(name: "host", summary: "", functions: [LoomFunction("read", ["name"], kind: .action, summary: "")])
        let libraries = LoomLibraries.standard.merged(with: LoomLibraries([library]))
        libraries.implementAction("host.read") { arguments, call in
            guard let field = (call.origin as? any LoomSecretFieldHost)?.secretField(arguments[0].text) else { return XCTFail("the page is a host of private fields") }
            heard.append(field.isAttached ? field.text : nil)
        }
        context.libraries = libraries
        try open("""
            import host
            state shown = true
            VStack {
                if shown { TextField("Pass").secure().secretField("pin").id("pin").frame(width: 200, height: 30).onTap { host.read("pin") } } else { Text("Gone").onAppear { host.read("pin") } }
                TextField("Name").id("name").frame(width: 200, height: 30)
            }
            on leave() { shown = false; host.read("pin") }
            on again() { host.read("pin") }
            """, context: context) { host, _, _ in
            XCTAssertTrue(host.focusField(id: "pin", selectAll: false))
            type("hunter2", host)
            host.doCommand(by: #selector(NSResponder.insertNewline(_:)))
            XCTAssertEqual(heard, ["hunter2"])
            host.session.handle("leave", [])
            host.layoutSubtreeIfNeeded()
            host.session.handle("again", [])
            XCTAssertEqual(heard.count, 4)
            XCTAssertFalse(heard.contains(""), "\(heard)")
            XCTAssertEqual(heard.suffix(2), [nil, nil])
        }
    }

    func testToolsHideACopyOfThePrivateText() throws {
        let journal = LoomDiagnostics()
        var entries: [String] = []
        journal.onEntry = { entries.append("\($0.arguments) \(String(describing: $0.value)) \(String(describing: $0.previous))") }
        for field in [#"TextField("Pass").secure()"#, #"TextField("Pass", text: $pin).secure()"#] {
            entries = []
            try journal.withRecording {
                try open("state pin = \"\"\nstate copy = \"\"\nVStack { \(field).id(\"field\").frame(width: 200, height: 30).onChange { copy = newValue; emit(\"changed\", newValue) }; Text(copy).id(\"copy\") }") { host, _, _ in
                    XCTAssertTrue(host.focusField(id: "field", selectAll: false))
                    type("hunter2", host)
                    host.doCommand(by: #selector(NSResponder.deleteBackward(_:)))
                    host.layoutSubtreeIfNeeded()
                    XCTAssertEqual(host.session.value(of: "copy"), .string("hunter"))
                    XCTAssertTrue(host.session.hiddenFields.any)
                    XCTAssertEqual(host.session.redactor().value(.string("hunter")), .string(LoomRustSession.redacted), field)
                    if field.contains("$pin") { XCTAssertFalse("\(host.agentTree(limit: 100, details: true))".contains("hunter"), field) }
                }
            }
            XCTAssertFalse(entries.isEmpty)
            XCTAssertFalse(entries.contains { $0.contains("hunt") }, field)
        }
    }

    func testTabTakesTheKeysToTheNextPrivateField() throws {
        try open("""
            state pin = ""
            state name = ""
            VStack {
                TextField("Password", text: $pin).secure().frame(width: 200, height: 30).id("masked")
                TextField("Named").secretField("auth.pin").frame(width: 200, height: 30).id("named")
                CodeField(count: 5).secretField("auth.code").frame(width: 200, height: 40).id("code")
                TextField("Name", text: $name).frame(width: 200, height: 30).id("name")
            }
            """) { host, _, _ in
            let named = host.secretField("auth.pin"), code = host.secretField("auth.code")
            func texts() -> [String] { [host.session.value(of: "pin")?.asString ?? "", named.text, code.text, host.session.value(of: "name")?.asString ?? ""] }
            XCTAssertTrue(host.focusField(id: "masked", selectAll: false))
            type("12", host)
            for (command, text, all) in [
                (#selector(NSResponder.insertTab(_:)), "34", ["12", "34", "", ""]),
                (#selector(NSResponder.insertTab(_:)), "56", ["12", "34", "56", ""]),
                (#selector(NSResponder.insertTab(_:)), "78", ["12", "34", "56", "78"]),
                (#selector(NSResponder.insertBacktab(_:)), "9", ["12", "34", "569", "78"]),
                (#selector(NSResponder.insertBacktab(_:)), "0", ["12", "0", "569", "78"]),
                (#selector(NSResponder.insertBacktab(_:)), "1", ["1", "0", "569", "78"]),
            ] {
                host.doCommand(by: command)
                type(text, host)
                XCTAssertEqual(texts(), all)
            }
            XCTAssertFalse(everything(host).contains("569"))
        }
    }

    func testAFreedViewGivesTheKeyboardBack() throws {
        weak var gone: LoomMacPageView?
        try autoreleasepool {
            let page = try LoomApp.open(document: "private", in: Destination { page, _, values, _ in
                let host = LoomMacPageView(page: page, document: try LoomCompiler.compile(self.masked), context: LoomUIContext(theme: .light, localize: { $0 }), values: values, frame: CGRect(x: 0, y: 0, width: 260, height: 160), images: nil)
                try page.attach(host.session)
                let window = Window(contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: true)
                window.isReleasedWhenClosed = false
                window.contentView = host
                host.apply(.init(), context: nil)
                host.layoutSubtreeIfNeeded()
                XCTAssertTrue(host.focusField(id: "pin", selectAll: false))
                gone = host
            }, values: [:], environment: .init(), events: self)
            page.close()
        }
        XCTAssertNil(gone)
        XCTAssertEqual(turns, [true, false])
    }

    func testAHostTextIsShownWithoutEnteringTheDocument() throws {
        try open(#"HStack { Text("").secretText("word", format: "1. %@").id("word"); Spacer() }"#) { host, _, _ in
            func width() -> CGFloat { host.layoutSubtreeIfNeeded(); return host.pageRect(id: "word", skipHidden: true)?.width ?? 0 }
            func drawn(_ layer: CALayer) -> Bool { layer.contents != nil || (layer.sublayers ?? []).contains(where: drawn) }
            let before = LoomSharedTextBoxes.shared.count
            XCTAssertEqual(width(), 0)
            (host as any LoomSecretFieldHost).setSecretText("abandon", for: "word")
            let short = width()
            XCTAssertGreaterThan(short, 0)
            XCTAssertTrue(drawn(try XCTUnwrap(host.layer)))
            host.setSecretText("abandonment", for: "word")
            XCTAssertGreaterThan(width(), short)
            XCTAssertEqual(LoomSharedTextBoxes.shared.count, before)
            XCTAssertNil(host.snapshot(id: "word", scale: 1))
            XCTAssertFalse((host.accessibilityChildren() ?? []).contains { ($0 as? LoomAccessibilityElement)?.accessibilityLabel()?.contains("abandon") == true })
            let told = String(decoding: try XCTUnwrap(host.session.handle).observation([.string("inspect"), .int(0), .int(128), .bool(true)]), as: UTF8.self)
            XCTAssertTrue(told.contains("word"))
            XCTAssertFalse(told.contains("abandon"))
            host.setSecretText(nil, for: "word")
            XCTAssertEqual(width(), 0)
        }
    }
}
