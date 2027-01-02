@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class NativeControlStageTests: OpenStageTestCase {
    private final class Input: LoomNativeTextInput, LoomHostProvider, LoomFocusProvider {
        let field = LoomHostView(frame: .zero)
        var nativeHost: LoomHost { field }
        var focusTarget: LoomFocusTarget? { field }
        var onSubmit: ((String) -> Void)?
        var shakes = 0
        func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) { field.backgroundColor = theme.isDark ? .white : .black }
        func shake() { shakes += 1 }
    }

    private let size = CGSize(width: 200, height: 80)
    private let source = """
    state name = "Hosted"
    state city = "Drawn"
    VStack(spacing: 0) {
        TextField("Name", text: $name).frame(width: 200, height: 40).accessibilityLabel("Name").id("name")
        SearchField("City", text: $city).frame(width: 200, height: 40).accessibilityLabel("City").id("city")
    }
    """

    override func setUp() {
        super.setUp()
        prepareDesktopText()
        hold(Desktop.drawsFrames, true) { Desktop.drawsFrames = $0 }
    }

    private func context(_ theme: LoomTheme = .light, hosted input: Input?) -> LoomUIContext {
        LoomUIContext(theme: theme, localize: { $0 }, nativeControls: [.textField], makeNativeControl: input.map { input in { element, _ in element.kind == .textField ? input : nil } },
                      measureNativeControl: { element, _ in element.id == "tall" ? CGSize(width: 50, height: 61) : nil })
    }

    private func show(_ source: String, _ context: LoomUIContext) throws -> (view: LoomView, screen: Screen) {
        let window = LoomViewWindow(size: size)
        let view = LoomView(document: try LoomCompiler.compile(source), context: context, frame: window.root.bounds, trust: .app)
        view.backgroundToken = "clear"
        window.root.addSubview(view)
        stage = try DesktopStage(window, title: "Loom")
        stage.show()
        stage.arrange(in: size, scale: 1, time: 0)
        view.updateNow()
        return (view, try XCTUnwrap(view.surface as? Screen))
    }

    private func hold(_ source: String, in input: Input, _ size: CGSize) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), frame: CGRect(origin: .zero, size: size), trust: .app)
        input.field.addSubview(view)
        return view
    }

    private func draw() {
        for _ in 0..<3 { frame(Float(size.width), Float(size.height), 1, LoomHostClock.now) }
    }

    private func ink(_ view: LoomView, _ rows: Range<Int>) throws -> Int {
        let image = try XCTUnwrap(view.snapshotImage(scale: 1))
        return rows.reduce(0) { found, y in found + (0..<image.width).filter { image.pixels[y * image.bytesPerRow + $0 * 4 + 3] > 0 }.count }
    }

    func testTheDocumentDrawsNothingWhereAControlStands() throws {
        for theme in [LoomTheme.light, .dark] {
            let (view, _) = try show(source, context(theme, hosted: Input()))
            XCTAssertEqual(try ink(view, 0..<40), 0)
            XCTAssertGreaterThan(try ink(view, 40..<80), 0)
            view.update(context: context(theme, hosted: nil))
            XCTAssertGreaterThan(try ink(view, 0..<40), 0)
        }
    }

    func testAControlIsMeasuredByItsHostOnlyWhileTheHostMakesIt() throws {
        let tall = "state name = \"\"\nVStack { TextField(\"Name\", text: $name).id(\"tall\") }"
        let (view, _) = try show(tall, context(hosted: Input()))
        XCTAssertEqual(view.element(id: "tall")?.frame.height, 61)
        view.update(context: context(hosted: nil))
        XCTAssertEqual(view.element(id: "tall")?.frame.height, 28)
    }

    func testFocusGoesToTheControlAndNotToAHiddenField() throws {
        let input = Input()
        let (view, screen) = try show(source, context(hosted: input))
        XCTAssertTrue(screen.focus(on: "city"))
        XCTAssertEqual(view.focusedFieldId, "city")
        XCTAssertTrue(screen.focus(on: "name"))
        XCTAssertTrue(view.window?.focusTarget === input.field)
        XCTAssertNil(screen.typing)
        XCTAssertEqual(view.focusedFieldId, "name")
        XCTAssertTrue(screen.focus(on: "city"))
        XCTAssertFalse(view.window?.focusTarget === input.field)
        XCTAssertEqual(view.focusedFieldId, "city")
    }

    func testTheHostFindsAndFocusesEachOfItsControlsByName() throws {
        var made: [String: Input] = [:]
        func hosting(_ theme: LoomTheme) -> LoomUIContext {
            LoomUIContext(theme: theme, localize: { $0 }, nativeControls: [.textField], makeNativeControl: { element, _ in
                guard element.kind == .textField else { return nil }
                let input = Input()
                made[element.id] = input
                return input
            })
        }
        let (view, _) = try show("""
        state name = ""
        state city = ""
        VStack { Text(focusedField); TextField("Name", text: $name).id("name"); TextField("City", text: $city).id("city") }
        """, hosting(.light))
        draw()
        XCTAssertTrue(view.firstTextInputResponder() === made["name"]?.field)
        for id in ["name", "city", "name"] {
            XCTAssertTrue(view.textInputResponder(id: id) === made[id]?.field, id)
            XCTAssertTrue(view.focusField(id: id), id)
            XCTAssertTrue(view.window?.focusTarget === made[id]?.field, id)
            draw()
            XCTAssertTrue(view.window?.focusTarget === made[id]?.field, "\(id) after a frame")
            XCTAssertEqual(view.focusedFieldId, id)
            XCTAssertEqual(view.runtime.value(of: "$focusedField"), .string(id))
        }
        let old = try XCTUnwrap(made["name"])
        view.update(context: hosting(.dark))
        draw()
        XCTAssertFalse(made["name"] === old)
        XCTAssertTrue(view.window?.focusTarget === made["name"]?.field)
    }

    func testASecretFieldIsNeverAskedOfTheHostAndThePageTakesItsText() throws {
        var made: [String] = []
        let context = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.textField], makeNativeControl: { element, _ in
            made.append(element.id)
            return Input()
        })
        let (view, screen) = try show("""
        state log = []
        state busy = false
        TextField("Password").disabled(busy).secretField("password").onChange { log = log + [newValue] }.onTap { log = log + ["sent"] }.id("password")
        """, context)
        draw()
        let secret = view.secretField("password")
        var sent: [String] = []
        secret.onSubmit = { sent.append($0) }
        XCTAssertEqual(made, [])
        XCTAssertTrue(secret.isAttached)
        XCTAssertTrue(secret.focus())
        draw()
        XCTAssertEqual(view.focusedFieldId, "password")
        screen.type("hunter2")
        XCTAssertEqual(secret.text, "hunter2")
        XCTAssertEqual(view.runtime.value(of: "log"), .list([LoomSecretEdit.report("hunter2")]))
        secret.submit()
        XCTAssertEqual(sent, ["hunter2"])
        view.runtime.set("busy", .bool(true))
        screen.unfocus()
        draw()
        view.runtime.set("busy", .bool(false))
        draw()
        XCTAssertNil(view.focusedFieldId)
        view.shake(id: "password")
        draw()
        XCTAssertEqual(screen.hostedPage?.observe([.string("shaking"), .string("password"), .bool(false)])?.firstFlag, true)
        XCTAssertEqual(view.focusedFieldId, "password")
    }

    func testAPageInASlotKeepsTheCaretWhenThePageAroundItChanges() throws {
        let slot = #"Media("editor").fillWidth().fillHeight()"#
        let (page, _) = try show("state row = false\nif row { HStack { \(slot) } } else { \(slot) }", context(hosted: nil))
        let editor = LoomView(document: try LoomCompiler.compile(source), frame: page.bounds, trust: .app)
        page.media = { _, _ in LoomHostedControl(editor) }
        XCTAssertTrue(editor.focusField(id: "name"))
        let target = try XCTUnwrap(page.window?.focusTarget)
        page.runtime.set("row", .bool(true))
        page.updateNow()
        XCTAssertEqual(editor.focusedFieldId, "name")
        XCTAssertTrue(page.window?.focusTarget === target)
        page.update(context: page.context, document: try LoomCompiler.compile(slot))
        XCTAssertEqual(editor.focusedFieldId, "name")
        XCTAssertTrue(page.window?.focusTarget === target)
    }

    func testAViewMayUpdateWhileTheFieldOfItsFormerDocumentLosesTheFocus() throws {
        let input = Input(), (view, screen) = try show(source, context(hosted: input))
        XCTAssertTrue(screen.focus(on: "name"))
        var updates = 0
        let observer = NotificationCenter.default.addObserver(forName: LoomViewWindow.didChangeFocusNotification, object: view.window, queue: nil) { _ in
            updates += 1
            view.update(context: self.context(.dark, hosted: input))
        }
        defer { NotificationCenter.default.removeObserver(observer) }
        view.update(context: context(hosted: input), document: try LoomCompiler.compile(source.replacingOccurrences(of: "City", with: "Town")))
        XCTAssertEqual(updates, 0)
        XCTAssertTrue(input.field.superview === view)
        XCTAssertTrue(view.window?.focusTarget === input.field)
        view.update(context: context(hosted: input), document: try LoomCompiler.compile("Rect()"))
        XCTAssertEqual(updates, 1)
        XCTAssertNil(view.window?.focusTarget)
        XCTAssertNil(input.field.superview)
    }

    func testAClickReachesAViewAboveNativesAndNotTheHostedControlUnderIt() throws {
        for (cover, taps) in [("", 0), (".aboveNatives()", 1)] {
            let input = Input(), inner = try hold("state taps = 0\nRect().fill(\"#ffffff\").frame(width: 200, height: 80).onTap { taps = taps + 1 }", in: input, size)
            let (view, _) = try show("""
            state name = ""
            state taps = 0
            ZStack {
                TextField("Name", text: $name).frame(width: 200, height: 80).id("name")
                Rect().fill("#336699").frame(width: 100, height: 40).onTap { taps = taps + 1 }\(cover)
            }
            """, context(hosted: input))
            draw()
            stage.screen.down(CGPoint(x: 100, y: 40), button: 0, clicks: 1, modifiers: 0)
            stage.screen.up(CGPoint(x: 100, y: 40), button: 0, clicks: 1, modifiers: 0)
            XCTAssertEqual(view.runtime.value(of: "taps"), .int(taps), cover)
            XCTAssertEqual(inner.runtime.value(of: "taps"), .int(1 - taps), cover)
        }
    }

    func testAHostedControlFollowsTheAccessibilityRoleAroundIt() throws {
        for (role, quiet, reading) in [("groupWithChildren", ["amber leaf"], ["amber leaf"]), ("sensitive", [], ["amber leaf"]), ("none", [], [])] {
            let input = Input()
            _ = try hold("Text(\"amber leaf\")", in: input, CGSize(width: 200, height: 28))
            _ = try show("state name = \"\"\nVStack { TextField(\"Name\", text: $name).id(\"name\") }.accessibility(role: \"\(role)\")", context(hosted: input))
            draw()
            func read(_ sensitive: Bool) -> [String] { stage.screen.accessNodes(readsSensitive: sensitive).map(\.label).filter { !$0.isEmpty } }
            XCTAssertEqual(read(false), quiet, role)
            XCTAssertEqual(read(true), reading, role)
        }
    }

    func testTheScreenReaderFindsTheFieldOnlyOnce() throws {
        let (view, screen) = try show(source, context(hosted: Input()))
        draw()
        XCTAssertEqual(screen.accessNodes().map(\.label), ["City"])
        view.update(context: context(hosted: nil))
        XCTAssertEqual(screen.accessNodes().map(\.label), ["Name", "City"])
    }

    func testARefusedFieldOfTheAppShakesItself() throws {
        let input = Input()
        var beeps = 0
        hold(Screen.beep, { beeps += 1 }) { Screen.beep = $0 }
        let (view, _) = try show("""
        state name = "Hosted"
        state city = "Drawn"
        VStack(spacing: 0) {
            HStack { TextField("Name", text: $name).frame(width: 200, height: 40).id("name") }.id("row")
            SearchField("City", text: $city).frame(width: 200, height: 40).id("city")
        }
        """, context(hosted: input))
        for (id, silent) in [("name", false), ("row", false), ("name", true)] { view.shake(id: id, silent: silent) }
        draw()
        XCTAssertEqual(input.shakes, 3)
        XCTAssertEqual(beeps, 0)
        view.shake(id: "city")
        draw()
        XCTAssertEqual(input.shakes, 3)
        XCTAssertEqual(beeps, 1)
    }

    func testShakeWholeMovesContainerAndHostedControlTogetherAndBeepsOnce() throws {
        let inside = Input(), outside = Input()
        var beeps = 0
        hold(Screen.beep, { beeps += 1 }) { Screen.beep = $0 }
        let context = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.textField], makeNativeControl: { element, _ in
            guard element.kind == .textField else { return nil }
            return element.id == "inside" ? inside : outside
        })
        let (view, screen) = try show("""
        state a = ""
        state b = ""
        VStack(spacing: 0) {
            HStack { TextField("Inside", text: $a).frame(width: 120, height: 30).id("inside") }.frame(width: 180, height: 40).background(.card).id("card")
            TextField("Outside", text: $b).frame(width: 120, height: 30).id("outside")
        }
        """, context)
        let card = try XCTUnwrap(screen.element(withId: "card")), now = 5.0
        LoomHostMotion.now = { now }
        view.shakeWhole(id: "card")
        XCTAssertEqual(beeps, 1)
        frame(Float(size.width), Float(size.height), 1, now)
        XCTAssertEqual(beeps, 1)
        var shift = screen.hostedPage?.observe([.string("shakeOffset"), .string(card.style.id)])
        XCTAssertEqual(try XCTUnwrap(shift?.double()), -LoomShakeMotion.distance)
        XCTAssertEqual(Double(inside.field.shownFrame.minX - inside.field.frame.minX), -LoomShakeMotion.distance, accuracy: 0.01)
        XCTAssertEqual(Double(outside.field.shownFrame.minX - outside.field.frame.minX), 0)
        XCTAssertEqual(inside.shakes, 0)
        XCTAssertFalse(view.window?.focusTarget === inside.field)
    }

    func testAHostedViewIsNotPicturedOnceItsProtectionIsAsked() throws {
        for content in ["TextField(\"Name\", text: $name)", "Media(\"video\")"] {
            for (own, around) in [("", ""), (".preventsCapture(secret)", ""), ("", ".preventsCapture(secret)")] {
                let input = Input(), note = "\(content)\(own) in a view\(around)"
                let (view, _) = try show("""
                state secret = false
                state name = "Hosted"
                ZStack { \(content).frame(width: 200, height: 40)\(own).id("name") }\(around)
                """, context(hosted: input))
                view.media = { _, _ in input }
                view.updateNow()
                draw()
                let anchor = try XCTUnwrap(InteractionContentAnchor(region: { .init(view: input.field, rect: input.field.bounds) }).resolve(), note)
                XCTAssertNotNil(anchor.transitionImage(), note)
                view.set("secret", .bool(true))
                XCTAssertTrue(input.field.superview === view, note)
                XCTAssertEqual(anchor.transitionImage() != nil, own + around == "", note)
            }
        }
    }
}
