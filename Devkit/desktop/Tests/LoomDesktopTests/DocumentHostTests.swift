import LoomCompiler
import LoomCore
import LoomNavigation
@testable import LoomDesktop
@_spi(LoomDesktop) @testable import LoomRenderer
import LoomUI
import XCTest

final class DocumentHostTests: ScreenTestCase {
    override func setUp() {
        super.setUp()
        hold(GlassHost.capturing, false) { GlassHost.capturing = $0 }
    }

    override var size: CGSize { CGSize(width: 300, height: 100) }
    private func form(_ rows: [String], state: String = "") throws -> Screen {
        try make(state + "\nVStack {\n" + rows.joined(separator: "\n") + "\n}")
    }

    private func changingField(onChange: Bool = false) throws -> Screen {
        let modifier = onChange ? ".onChange { events = events + [newValue] }" : #".id("key")"#
        return try form([#"TextField("Input").secretField(hidden ? "key" : "")"# + modifier], state: "state hidden = true" + (onChange ? "\nstate events = []" : ""))
    }

    private var attachments = 0, submissions: [String] = []

    private func track(_ field: LoomSecretField) -> LoomSecretField {
        field.onAttach = { [unowned self] in attachments += 1 }
        field.onSubmit = { [unowned self] in submissions.append($0) }
        return field
    }

    func testAHostUpdatesTheMountedDocumentAndReportsTheCurrentViewport() throws {
        let screen = try open("state title = \"Before\"\nVStack { Text(title).id(\"title\") }")
        let host: any LoomDocumentHost = screen
        XCTAssertEqual(host.bounds.size, screen.initialSize)
        host.runtime.set("title", .string("After"))
        host.updateNow()
        let resized = CGSize(width: 400, height: 160)
        screen.frame(resized, scale: 1, time: 1)
        XCTAssertEqual(host.bounds.size, resized)
        XCTAssertEqual(screen.element(withId: "title")?.style.text, "After")
    }

    func testASourceCanReadItsOwnDocumentWhenTheScreenOpens() throws {
        let preview = LoomFunction("preview", [], kind: .source, access: .public, summary: "")
        let library = LoomLibrary(name: "signup", summary: "", functions: [preview])
        let libraries = LoomLibraries([library])
        var starts = 0
        libraries.implementSource("signup.preview") { _, call, update in
            starts += 1
            if starts == 1, let host = call.origin as? any LoomDocumentHost { update(host.runtime.value(of: "photo") ?? .null) }
            return {}
        }
        let document = try LoomCompiler.compile("""
        import signup
        state photo = "draft"
        state preview = "" from signup.preview()
        Text(preview)
        """, libraries: libraries)
        let fixture = Screen.Fixture(document: document, scenario: Scenario(), registry: libraries, libraries: { $0 }, prepare: { _ in })
        let screen = try Screen(Options(["signup.loom"]), fixture: fixture)
        XCTAssertEqual(screen.runtime.value(of: "preview"), .string("draft"))
        XCTAssertEqual(starts, 1)
    }

    func testSecretInputCanBeFilledAndSubmittedByTheHostOrTheKeyboard() throws {
        let screen = try form([#"TextField("Password").secure(true).secretField("password").id("entry").onChange { edits = edits + [newValue] }"#], state: "state edits = []")
        let host: any LoomSecretFieldHost = screen
        let field = track(host.secretField("password"))
        var legacy: [String] = []
        screen.submitted = { legacy.append("\($0) \($1)") }
        XCTAssertFalse(field.isAttached)
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertTrue(host.secretField("password") === field)
        XCTAssertTrue(field.isAttached)
        field.set("draft")
        XCTAssertTrue(field.focus())
        field.submit()
        field.clear()
        XCTAssertEqual(field.text, "")
        XCTAssertEqual(host.runtime.value(of: "edits"), .list([]))
        screen.type("typed")
        screen.key("enter", modifiers: 0)
        screen.frame(screen.initialSize, scale: 1, time: 1)
        XCTAssertEqual(attachments, 1)
        XCTAssertEqual(field.text, "typed")
        XCTAssertEqual(submissions, ["draft", "typed"])
        XCTAssertEqual(legacy, ["password draft", "password typed"])
        XCTAssertEqual(host.runtime.value(of: "edits"), .list([.record(["kind": .string("type"), "length": .int(5)])]))
        screen.unfocus()
        field.clear()
        XCTAssertTrue(screen.findRustField(.string("entry"), 0))
        screen.type("sample")
        screen.key("enter", modifiers: 0)
        XCTAssertEqual(submissions, ["draft", "typed", "sample"])
        field.clear()
        screen.type("retry")
        XCTAssertEqual(field.text, "retry")
    }

    private func staged(_ source: String) throws -> (stage: DesktopStage, view: LoomView, draw: () -> Void) {
        let drew = Desktop.drawsFrames, before = LoomView.makeSurface, window = LoomViewWindow(size: size)
        addTeardownBlock { (LoomView.makeSurface, Desktop.drawsFrames) = (before, drew) }
        prepareDesktopText()
        DesktopStage.install()
        Desktop.drawsFrames = true
        let stage = try DesktopStage(window, title: "Fields")
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        func draw() { for _ in 0 ..< 3 { stage.draw(in: window.root.frame.size) } }
        draw()
        return (stage, view, draw)
    }

    func testFocusedSecretCodeDrawsInsideItsHostWithoutAPublicPicture() throws {
        hold(GlassHost.capturing, false) { GlassHost.capturing = $0 }
        let (stage, view, draw) = try staged(#"CodeField(count: 4).secretField("code").frame(width: 204, height: 40)"#)
        let page = try XCTUnwrap(view.surface as? Screen)
        XCTAssertTrue(view.secretField("code").focus())
        for secure in [false, true] {
            view.setAccessibilitySubrole(secure ? .secureTextField : nil)
            draw()
            presentFrame(stage.screen, stage.screen.size)
            XCTAssertEqual(page.isSecret, secure)
            XCTAssertTrue(page.editing && page.drawsRustPage && stage.screen.drawsRustPage)
            XCTAssertNil(page.presentedPicture().image)
            XCTAssertNil(stage.screen.presentedPicture().image)
        }
    }

    func testAFieldTheHostBringsTakesTheInputOfItsName() throws {
        let source = #"VStack { TextField("Password").secure(true).secretField("password").id("entry") }"#
        let (stage, view, draw) = try staged(source)
        defer { withExtendedLifetime(stage) {} }
        let early = LoomSecretField(), late = track(LoomSecretField())
        early.onAttach = { [weak early] in early?.set("saved") }
        view.bindSecretField("password", early)
        XCTAssertEqual(early.text, "saved")
        view.bindSecretField("password", late)
        XCTAssertFalse(early.isAttached)
        XCTAssertTrue(view.secretField("password") === late)
        XCTAssertEqual(late.text, "saved")
        view.bindSecretField("password", late)
        XCTAssertEqual(attachments, 1)
        late.submit()
        XCTAssertEqual(submissions, ["saved"])
        view.bindSecretField("", early)
        XCTAssertFalse(early.isAttached)
        view.update(context: view.context, document: try LoomCompiler.compile(source + "\n"))
        view.update(context: view.context, document: try LoomCompiler.compile("state step = 2\n" + source))
        draw()
        XCTAssertTrue(view.secretField("password") === late)
        XCTAssertTrue(late.isAttached)
        XCTAssertEqual(late.text, "")
        let page = try XCTUnwrap(view.surface as? Screen)
        XCTAssertTrue(page.findRustField(.string("entry"), 0))
        for attempt in ["first", "retry"] {
            if attempt == "retry" { view.shake(id: "entry"); draw() }
            page.type(attempt)
            page.key("enter", modifiers: 0)
            XCTAssertTrue(page.hostedPage?.secretText("password") == attempt && submissions.last == attempt)
        }
    }

    func testTheHostOpensFillsAndClosesTheSearchOfADocument() throws {
        let (stage, view, draw) = try staged("""
        state query = ""
        VStack {
            SearchField("Search", text: $query).id("search")
            TextField("Name").id("name")
        }
        """)
        defer { withExtendedLifetime(stage) {} }
        let screen = try XCTUnwrap(view.surface as? Screen)
        XCTAssertNil(view.focusedFieldId)
        XCTAssertTrue(view.focusField(id: "search"))
        XCTAssertEqual(view.focusedFieldId, "search")
        view.runtime.set("query", .string("york"))
        draw()
        XCTAssertEqual(screen.typing?.edit.text, "york")
        screen.type(" city")
        XCTAssertEqual(view.runtime.value(of: "query"), .string("york city"))
        screen.unfocus()
        XCTAssertNil(view.focusedFieldId)
        XCTAssertTrue(view.focusField(id: "search"))
        screen.key("escape", modifiers: 0)
        XCTAssertEqual(view.runtime.value(of: "query"), .string(""))
        XCTAssertNil(view.focusedFieldId)
    }

    func testCodeBindingLosesTheOldValueAndReattachesOnlyToASecretField() throws {
        let screen = try make("""
        state shown = true
        VStack {
            if shown {
                CodeField(count: 4).secretField("code").id("entry").frame(width: 204, height: 40)
            } else {
                TextField("Name").id("code")
            }
        }
        """)
        let field = track(screen.secretField("code"))
        screen.frame(screen.initialSize, scale: 1, time: 0)
        field.set("1234")
        field.submit()
        XCTAssertEqual(submissions, ["1234"])
        screen.runtime.set("shown", .bool(false))
        screen.frame(screen.initialSize, scale: 1, time: 1)
        XCTAssertFalse(field.isAttached)
        XCTAssertFalse(field.focus())
        XCTAssertEqual(field.text, "")
        field.set("9876")
        field.submit()
        XCTAssertEqual(screen.text("code"), "")
        screen.runtime.set("shown", .bool(true))
        screen.frame(screen.initialSize, scale: 1, time: 2)
        XCTAssertTrue(field.isAttached)
        XCTAssertEqual(attachments, 2)
        XCTAssertEqual(field.text, "")
        XCTAssertTrue(field.focus())
        screen.type("5678")
        XCTAssertEqual(submissions, ["1234", "5678"])
    }

    func testBindingAfterLayoutDoesNotKeepTheScreenAlive() throws {
        weak var mounted: Screen?
        let field: LoomSecretField
        do {
            let screen = try open(#"VStack { TextField("Password").secretField("password") }"#)
            mounted = screen
            field = screen.secretField("password")
            XCTAssertTrue(field.isAttached)
            field.set("temporary")
            XCTAssertEqual(field.text, "temporary")
        }
        XCTAssertNil(mounted)
        XCTAssertFalse(field.isAttached)
        XCTAssertFalse(field.focus())
        XCTAssertEqual(field.text, "")
    }

    func testSecretAndOrdinaryFieldsWithTheSameNameStaySeparateInEitherOrder() throws {
        let secret = #"TextField("Password").secure(true).secretField("password").id("entry")"#
        let ordinary = #"TextField("Nonsecret").id("password")"#
        for fields in [[secret, ordinary], [ordinary, secret]] {
            let screen = try form(fields)
            submissions.removeAll()
            let field = track(screen.secretField("password"))
            screen.frame(screen.initialSize, scale: 1, time: 0)
            XCTAssertTrue(field.focus())
            field.set("Synthetic-1a2b")
            field.submit()
            screen.frame(screen.initialSize, scale: 1, time: 1)
            XCTAssertEqual(submissions, ["Synthetic-1a2b"])
            XCTAssertEqual(screen.accessNodes().first(where: \.focused)?.label, "Password")
            XCTAssertEqual(screen.accessNodes().map(\.value), ["", ""])
            screen.setText("password", "Legacy")
            screen.submit("password")
            screen.frame(screen.initialSize, scale: 1, time: 2)
            XCTAssertEqual(submissions, ["Synthetic-1a2b", "Legacy"])
            XCTAssertEqual(screen.accessNodes().map(\.value), ["", ""])
        }
    }

    func testHostCodeInputNormalizesDigitsAndSubmitsOnlyACompleteCode() throws {
        let screen = try form([#"CodeField(count: 4).secretField("code").id("cells").frame(width: 204, height: 40)"#,
                               #"Button("Next").onTap { emit("submit") }"#])
        let field = track(screen.secretField("code"))
        screen.frame(screen.initialSize, scale: 1, time: 0)
        field.set("1a2b")
        field.submit()
        XCTAssertEqual(field.text, "12")
        XCTAssertTrue(submissions.isEmpty)
        field.set("١٢3456789")
        XCTAssertEqual(field.text, "1234")
        field.submit()
        XCTAssertEqual(submissions, ["1234"])
        screen.unfocus()
        field.clear()
        screen.hear { name, _ in if name == "submit" { field.submit() } }
        XCTAssertTrue(screen.findRustField(.string("cells"), 0))
        screen.key("left", modifiers: 0)
        screen.type("8")
        screen.type("567")
        XCTAssertEqual(submissions, ["1234"])
        screen.perform(try node(screen, "Next"), .press, value: 0, text: "")
        XCTAssertEqual(submissions, ["1234", "5678"])
        field.clear()
        screen.type("1")
        XCTAssertEqual(field.text, "1")
        screen.type("234")
        XCTAssertEqual(submissions, ["1234", "5678", "1234"])
    }

    private func hideTypedSecret(_ screen: Screen) throws -> LoomSecretField {
        let field = screen.secretField("key")
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertTrue(field.focus())
        field.set("Synthetic")
        screen.runtime.set("hidden", .bool(false))
        screen.frame(screen.initialSize, scale: 1, time: 1)
        XCTAssertFalse(field.isAttached)
        XCTAssertEqual(screen.accessNodes().first?.value, "")
        return field
    }

    func testChangingAFieldsRoleDoesNotExposeThePreviousValue() throws {
        let screen = try changingField()
        let field = try hideTypedSecret(screen)
        XCTAssertTrue(screen.focus(on: "key"))
        screen.type("Public")
        screen.runtime.set("hidden", .bool(true))
        screen.frame(screen.initialSize, scale: 1, time: 2)
        XCTAssertTrue(field.isAttached)
        XCTAssertEqual(field.text, "")
        field.set("Second")
        screen.runtime.set("hidden", .bool(false))
        screen.frame(screen.initialSize, scale: 1, time: 3)
        XCTAssertEqual(screen.accessNodes().first?.value, "Public")
    }

    func testAFieldRequestedDuringAttachmentIsReadyInTheSameFrame() throws {
        let screen = try form([#"TextField("First").secretField("a")"#,
                               #"TextField("Second").secretField("b")"#])
        let first = screen.secretField("a")
        var second: LoomSecretField?
        var calls = 0
        first.onAttach = { [weak screen] in
            calls += 1
            second = screen?.secretField("b")
            second?.onAttach = { [weak screen] in
                calls += 1
                XCTAssertTrue(screen?.secretField("a").isAttached == true)
            }
        }
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertTrue(try XCTUnwrap(second).isAttached)
        XCTAssertTrue(screen.secretField("b") === second)
        screen.frame(screen.initialSize, scale: 1, time: 1)
        XCTAssertEqual(calls, 2)
    }

    func testValuesSetBeforeLayoutReachTheRightKindOfField() throws {
        let screen = try form([#"TextField("Name").id("name")"#,
                               #"TextField("Password").secretField("proxy.password")"#])
        screen.setText("name", "Public")
        screen.setText("proxy.password", "Synthetic")
        XCTAssertEqual(screen.text("name"), "Public")
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertEqual(screen.accessNodes().map(\.value), ["Public", ""])
        XCTAssertEqual(screen.secretField("proxy.password").text, "Synthetic")
    }

    func testAReusedEditorCannotCarryASecretIntoAnOnChangeField() throws {
        let screen = try changingField(onChange: true)
        _ = try hideTypedSecret(screen)
        XCTAssertEqual(screen.runtime.value(of: "events"), .list([]))
    }

    func testSynchronousLayoutRetiresASecretEditorBeforeTheNextFrame() throws {
        let screen = try changingField()
        let field = screen.secretField("key")
        screen.frame(screen.initialSize, scale: 1, time: 0)
        var messages: [String] = []
        hold(Log.verbose, true) { Log.verbose = $0 }
        hold(Log.record, { messages.append($0) }) { Log.record = $0 }
        for update in [screen.updateNow, screen.relayout] {
            XCTAssertTrue(field.focus())
            field.set("Synthetic")
            screen.runtime.set("hidden", .bool(false))
            update()
            XCTAssertFalse(field.isAttached)
            XCTAssertEqual(field.text, "")
            XCTAssertEqual(screen.accessNodes().first?.value, "")
            for (key, modifiers) in [("left", 0), ("z", 18), ("z", 19)] as [(String, UInt32)] {
                screen.key(key, modifiers: modifiers)
                XCTAssertEqual(screen.typing?.edit.text ?? "", "", key)
                XCTAssertEqual(screen.accessNodes().first?.value, "", key)
            }
            XCTAssertFalse(messages.contains { $0.contains("Synthetic") })
            screen.runtime.set("hidden", .bool(true))
            update()
            XCTAssertTrue(field.isAttached)
            XCTAssertEqual(field.text, "")
        }
    }

    func testResizingACodeFieldTruncatesTheStoredAndFocusedCode() throws {
        let screen = try form([#"CodeField(count: length).secretField("code")"#], state: "state length = 6")
        let field = track(screen.secretField("code"))
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertTrue(field.focus())
        field.set("123456")
        screen.runtime.set("length", .int(4))
        screen.updateNow()
        XCTAssertEqual(field.text, "1234")
        XCTAssertEqual(screen.typing?.element?.style.secretField, "code")
        XCTAssertEqual(screen.hostedPage?.secretText("code"), "1234")
        field.submit()
        screen.frame(screen.initialSize, scale: 1, time: 1)
        screen.key("enter", modifiers: 0)
        XCTAssertEqual(submissions, ["1234", "1234"])
        screen.runtime.set("length", .int(6))
        screen.updateNow()
        XCTAssertEqual(screen.typing?.element.map(Field.limit), 6)
        field.submit()
        XCTAssertEqual(field.text, "1234")
        XCTAssertEqual(submissions, ["1234", "1234"])
    }

    func testLegacyValuesWaitForTheirFieldAndNeverPopulateAPublicNamesake() throws {
        let screen = try make("""
        state ready = false
        VStack {
            TextField("Public").id("key")
            if ready {
                TextField("Password").secretField("key")
                TextField("Name").id("name")
            }
        }
        """, size: CGSize(width: 300, height: 140))
        let field = screen.secretField("key")
        screen.setText("name", "Public name")
        screen.setText("key", "Synthetic")
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertFalse(field.isAttached)
        XCTAssertEqual(screen.accessNodes().map(\.value), [""])
        screen.setText("key", "Second")
        XCTAssertEqual(screen.accessNodes().map(\.value), [""])
        screen.runtime.set("ready", .bool(true))
        screen.updateNow()
        XCTAssertTrue(field.isAttached)
        XCTAssertEqual(field.text, "Second")
        XCTAssertEqual(screen.accessNodes().map(\.value), ["", "", "Public name"])
    }

    func testAttachmentCanHideItsFieldSynchronouslyWithoutReenteringAttachment() throws {
        let screen = try changingField()
        let field = screen.secretField("key")
        field.onAttach = { [weak screen, weak field, unowned self] in
            guard let screen, let field else { return }
            attachments += 1
            field.set("Synthetic")
            screen.runtime.set("hidden", .bool(false))
            screen.updateNow()
            XCTAssertFalse(field.isAttached)
            XCTAssertEqual(field.text, "")
            XCTAssertTrue(screen.accessNodes().allSatisfy { $0.value.isEmpty })
        }
        screen.frame(screen.initialSize, scale: 1, time: 0)
        XCTAssertEqual(attachments, 1)
        XCTAssertFalse(field.isAttached)
        XCTAssertEqual(screen.accessNodes().first?.value, "")
    }
}
