import AppKit
import CLoomBridge
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

private final class FakeInput: LoomNativeTextInput {
    static var created = 0
    let field = NSTextField()
    var shakes = 0
    var onSubmit: ((String) -> Void)?
    var view: NSView { field }
    var responder: NSResponder? { field }

    init() { FakeInput.created += 1 }

    func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) {
        if field.stringValue != element.text { field.stringValue = element.text }
    }

    func frame(for rect: CGRect) -> CGRect { rect.insetBy(dx: -5, dy: -8) }

    func shake() { shakes += 1 }
}

final class LazyTextFieldTests: LoomUITestCase {
    private func context(lazy: Bool) -> LoomUIContext {
        var context = LoomUIContext(theme: .light, localize: { $0 })
        guard !lazy else { return context }
        context.nativeControls = [.textField]
        context.makeNativeControl = { element, _ in element.kind == .textField ? FakeInput() : nil }
        return context
    }

    func makeView(lazy: Bool = true) throws -> (LoomMacPageView, NSWindow) {
        let doc = try LoomCompiler.compile(Self.fixture("lazy-fields"))
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 200))
        let view = openPage(document: doc, context: context(lazy: lazy), frame: NSRect(x: 0, y: 0, width: 300, height: 200))
        window.contentView = view
        view.updateNow()
        return (view, window)
    }

    func testFieldsAreDrawnUntilFocused() throws {
        FakeInput.created = 0
        let (view, window) = try makeView()
        defer { window.close() }
        XCTAssertEqual(FakeInput.created, 0)
        XCTAssertTrue(view.subviews.isEmpty)
        XCTAssertEqual(view.elements(where: { $0.kind == .textField }).map { $0.style.text.isEmpty ? $0.style.placeholder : $0.style.text }, ["hello", "second"])
        XCTAssertNotNil(view.pageRect(id: "a"))
        XCTAssertTrue(view.hasTextInput)
        XCTAssertEqual(FakeInput.created, 0)
        view.runtime.set("a", .string("changed"))
        view.updateNow()
        XCTAssertEqual(view.element(id: "a")?.style.text, "changed")
        XCTAssertEqual(FakeInput.created, 0)
    }

    func testHasEnteredTextFollowsFieldText() throws {
        let (view, window) = try makeView()
        defer { window.close() }
        XCTAssertTrue(view.hasEnteredText)
        view.runtime.set("a", .string(""))
        view.updateNow()
        XCTAssertFalse(view.hasEnteredText)
        XCTAssertTrue(view.focusField(id: "b"))
        view.runtime.set("b", .string("typed"))
        view.updateNow()
        XCTAssertTrue(view.hasEnteredText)
    }

    func testFocusFieldCreatesOnlyThatField() throws {
        FakeInput.created = 0
        let (view, window) = try makeView()
        defer { window.close() }
        XCTAssertTrue(view.focusField(id: "b"))
        XCTAssertEqual(view.focusedFieldId, "b")
        XCTAssertTrue(window.firstResponder === view)
        XCTAssertTrue(view.subviews.isEmpty)
        XCTAssertNotNil(view.pageRect(id: "a"))
        view.runtime.set("b", .string("typed"))
        view.updateNow()
        var active = view.editing?.body
        XCTAssertEqual(active?.text(), "typed")
        XCTAssertEqual(view.focusedFieldId, "b")
        XCTAssertEqual(FakeInput.created, 0)
    }

    func testFirstResponderShakeAndThemeKeepCreatedFields() throws {
        FakeInput.created = 0
        let (view, window) = try makeView(lazy: false)
        defer { window.close() }
        let first = try XCTUnwrap(view.firstTextInputResponder() as? NSTextField)
        XCTAssertEqual(first.stringValue, "hello")
        XCTAssertEqual(FakeInput.created, 2)
        view.shake(id: "b", silent: true)
        XCTAssertEqual(FakeInput.created, 2)
        view.replaceTheme(.dark)
        XCTAssertEqual(FakeInput.created, 2)
        XCTAssertTrue(view.nativeView(id: "a") === first)
        XCTAssertNotNil(view.nativeView(id: "b"))
    }

    func testClickOnDrawnFieldCreatesItWithoutSubmitting() throws {
        FakeInput.created = 0
        let (view, window) = try makeView()
        defer { window.close() }
        var emitted: [String] = []
        view.onEmit = { name, _ in emitted.append(name) }
        let frame = try XCTUnwrap(view.pageRect(id: "a"))
        let p = CGPoint(x: frame.midX, y: frame.midY)
        XCTAssertNil(view.focusedFieldId)
        var pointer = view.session.handle?.observe([.string("cursor"), .double(p.x), .double(p.y), .bool(false), .bool(false), .null, .bool(false), .bool(false), .bool(false)])
        XCTAssertEqual(pointer?.text(), "iBeam")
        let location = view.convert(p, to: nil)
        let down = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: location, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        let up = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseUp, location: location, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 0))
        NSApp.postEvent(up, atStart: false)
        view.mouseDown(with: down)
        XCTAssertEqual(FakeInput.created, 0)
        XCTAssertEqual(emitted, [])
        XCTAssertEqual(view.focusedFieldId, "a")
    }

    func testWithoutPreviewFieldsAreCreatedAtOnce() throws {
        FakeInput.created = 0
        let (view, window) = try makeView(lazy: false)
        defer { window.close() }
        XCTAssertEqual(FakeInput.created, 2)
        XCTAssertEqual(view.subviews.count, 2)
    }

    func testPreviewUpdatesWhenForegroundColorChanges() throws {
        FakeInput.created = 0
        let colored = try Self.fixture("lazy-fields-color")
        let doc = try LoomCompiler.compile(colored)
        let window = makeWindow(frame: NSRect(x: 0, y: 0, width: 300, height: 200))
        let view = openPage(document: doc, context: context(lazy: true), frame: window.contentView!.bounds)
        window.contentView = view
        view.updateNow()
        defer { window.close() }
        XCTAssertEqual(view.element(id: "a")?.effectiveForeground, .token("text"))
        XCTAssertEqual(FakeInput.created, 0)
        let before = try pixels(view)
        view.runtime.set("bad", .bool(true))
        view.updateNow()
        XCTAssertEqual(view.element(id: "a")?.effectiveForeground, .token("red"))
        XCTAssertNotEqual(try pixels(view), before)
        XCTAssertEqual(FakeInput.created, 0)
    }
}

extension EngineLeakTests {
    func testLazyTextFieldsAndTheirNativeControlsAreFreed() throws {
        weak var weakView: LoomMacPageView?
        weak var weakField: NSView?
        weak var weakLayer: CALayer?
        try autoreleasepool {
            let lab = LazyTextFieldTests()
            let (view, window) = try lab.makeView(lazy: false)
            XCTAssertTrue(view.focusField(id: "a"))
            weakView = view
            weakField = view.subviews.first
            weakLayer = view.layer
            window.makeFirstResponder(nil)
            window.contentView = nil
            window.close()
        }
        let deadline = Date().addingTimeInterval(5)
        while (weakView != nil || weakField != nil || weakLayer != nil) && Date() < deadline {
            autoreleasepool { RunLoop.main.run(until: Date().addingTimeInterval(0.005)) }
        }
        XCTAssertNil(weakView)
        XCTAssertNil(weakField)
        XCTAssertNil(weakLayer)
    }
}

final class AccessibilityGroupRefreshTests: LoomUITestCase {
    private let frame = CGRect(x: 0, y: 0, width: 300, height: 200)
    private let native = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.textField], makeNativeControl: { _, _ in FakeInput() })

    func testNamedActionsKeepTheirIndexesAndRejectUnavailableActions() throws {
        let view = try rendered("""
        state canInstall = false
        state canCheck = true
        state lastAction = -1
        Button("Updates") {}
            .accessibilityAction([canInstall ? "Install" : "", canCheck ? "Check" : ""]) { lastAction = action }
            .id("updates")
        """, width: 400, height: 280, trust: .app)
        let updates = try XCTUnwrap(view.element(id: "updates"))
        let check = try XCTUnwrap(spokenActions(view, updates).first?.handler)
        XCTAssertEqual(spokenActions(view, updates).map(\.name), ["Check"])
        XCTAssertEqual(check(), true)
        XCTAssertEqual(view.runtime.value(of: "lastAction"), .int(1))

        view.runtime.set("canInstall", .bool(true))
        set(view, "canCheck", .bool(false))
        XCTAssertEqual(check(), false)
        XCTAssertEqual(view.runtime.value(of: "lastAction"), .int(1))
        let install = try XCTUnwrap(spokenActions(view, updates).first?.handler)
        XCTAssertEqual(spokenActions(view, updates).map(\.name), ["Install"])
        XCTAssertEqual(install(), true)
        XCTAssertEqual(view.runtime.value(of: "lastAction"), .int(0))
    }

    func testHeldGroupRefreshesAfterUpdatesAndDocumentReplacement() throws {
        let document = try LoomCompiler.compile("""
        state hideEdit = false
        state name = "North"
        VStack {
            VStack {
                Text(name)
                Button("Edit") {}.hidden(hideEdit)
                Button("Duplicate") {}
            }.accessibility("Record", role: "groupWithChildren")
        }
        """)
        let frame = CGRect(x: 0, y: 0, width: 400, height: 280)
        let window = keepWindow(frame: frame, deferred: true)
        let view = openPage(document: document, frame: frame, trust: .app)
        window.contentView = view
        view.updateNow()
        let group = try XCTUnwrap(view.accessibilityChildren()?.first as? LoomAccessibilityElement)
        func labels(_ group: LoomAccessibilityElement) -> [String] {
            (group.accessibilityChildren() ?? []).compactMap { ($0 as? LoomAccessibilityElement)?.accessibilityLabel() }
        }
        XCTAssertEqual(labels(group), ["North", "Edit", "Duplicate"])
        let child = try XCTUnwrap(group.accessibilityChildren()?.last as? LoomAccessibilityElement)
        XCTAssertTrue(group.accessibilityChildren()?.last as? LoomAccessibilityElement === child)

        view.runtime.set("name", .string("South"))
        set(view, "hideEdit", .bool(true))
        XCTAssertEqual(labels(group), ["South", "Duplicate"])
        XCTAssertTrue(group.accessibilityChildren()?.last as? LoomAccessibilityElement === child)

        set(view, "hideEdit", .bool(false))
        XCTAssertEqual(labels(group), ["South", "Edit", "Duplicate"])
        view.update(context: LoomUIContext(theme: .light, localize: { $0 }), document: try LoomCompiler.compile("Text(\"Different screen\")"))
        view.updateNow()
        XCTAssertEqual(labels(group), [])
        XCTAssertEqual((view.accessibilityChildren()?.first as? LoomAccessibilityElement)?.accessibilityLabel(), "Different screen")
    }

    func testANativeFieldKeepsItsPlaceInTheTreeAndIsHit() throws {
        let view = openPage(document: try LoomCompiler.compile("""
        state name = ""
        VStack {
            Text("Above")
            TextField("Name", text: $name)
            Text("Below")
        }
        """), context: native, frame: frame, trust: .app)
        keepWindow(view)
        view.updateNow()
        let children = try XCTUnwrap(view.accessibilityChildren())
        XCTAssertEqual(children.count, 3)
        let field = try XCTUnwrap(children[1] as? NSTextField)
        XCTAssertEqual(children.compactMap { ($0 as? LoomAccessibilityElement)?.accessibilityLabel() }, ["Above", "Below"])
        let bounds = field.accessibilityFrame()
        let hit = try XCTUnwrap(view.accessibilityHitTest(CGPoint(x: bounds.midX, y: bounds.midY)) as AnyObject?)
        XCTAssertTrue(hit === field || hit === field.cell)
    }

    func testALinkInTheTreeTakesTheFrameOfItsText() throws {
        let view = shown(try openPage("""
        VStack {
            Text("Guide: [Terms](terms) and [More](more)").markdown().onLink { emit("link") }
        }
        """, width: frame.width, height: frame.height, trust: .app))
        let text = try XCTUnwrap(view.accessibilityChildren()?.first as? LoomAccessibilityElement)
        let links = try XCTUnwrap(text.accessibilityChildren() as? [LoomAccessibilityElement])
        XCTAssertEqual(links.map { $0.accessibilityLabel() }, ["Terms", "More"])
        XCTAssertFalse(text.accessibilityFrame().isEmpty)
        XCTAssertEqual(links.map { $0.accessibilityFrame() }, [text.accessibilityFrame(), text.accessibilityFrame()])
    }

    override func invokeTest() {
        let previous = LoomMacPageView.readsSensitive
        defer { LoomMacPageView.readsSensitive = previous }
        super.invokeTest()
    }

    func testASecretIsSpokenOnlyWhereANativeFieldOrNoPresenterReadItBefore() throws {
        func spoken(_ extra: String, sensitive: Bool) throws -> [String] {
            let view = openPage(document: try LoomCompiler.compile("""
            state name = ""
            VStack {
                Button { Text("Pin") Text("").secretText("word") }
                Text("").secretText("word")
                \(extra)
            }
            """), context: native, frame: frame, trust: .app)
            LoomMacPageView.readsSensitive = { sensitive }
            keepWindow(view)
            view.setSecretText(" s3cret ", for: "word")
            view.updateNow()
            XCTAssertTrue(view.isLive)
            return try XCTUnwrap(view.accessibilityChildren()).compactMap { $0 as? LoomAccessibilityElement }.flatMap { row -> [String] in
                let children = row.accessibilityChildren()?.compactMap { ($0 as? LoomAccessibilityElement)?.accessibilityLabel() } ?? []
                return [row.accessibilityLabel() ?? "", row.accessibilityValue() as? String ?? "", row.accessibilityHelp() ?? ""] + children
            }
        }
        let field = #"TextField("Extra", text: $name)"#
        let heard = try spoken(field, sensitive: true)
        XCTAssertEqual(Array(heard.prefix(3)), ["Pin", "s3cret", ""])
        XCTAssertFalse(heard.contains { $0.contains("s3cret ") })
        XCTAssertFalse(try spoken(field, sensitive: false).contains { $0.contains("s3cret") })
        for sensitive in [false, true] {
            let silent = try spoken(#"Text("End")"#, sensitive: sensitive)
            XCTAssertTrue(silent.contains { $0.contains("Pin") })
            XCTAssertFalse(silent.contains { $0.contains("s3cret") })
            XCTAssertFalse(silent.contains { $0.unicodeScalars.contains { (0xE000...0xF8FF).contains($0.value) } })
        }
        let spoiler = #"Rect().frame(width: 40, height: 40).particles(style: "spoiler", stationary: true, revealed: false)"#
        XCTAssertTrue(try spoken(spoiler, sensitive: true).contains("s3cret"))
    }

    func testNoBytesTheReadingHandsToRustHoldASecret() throws {
        let view = openPage(document: try LoomCompiler.compile("""
        state name = ""
        VStack {
            Button { Text("Pin") Text("").secretText("word") }
            Text("").secretText("word")
            TextField("Extra", text: $name)
        }
        """), context: native, frame: frame, trust: .app)
        let window = keepWindow(view)
        var calls: Set<String> = []
        LoomAccessibilityRole.crossing = { call, text in
            calls.insert("\(call)")
            if text.contains("accessTree") { calls.insert("accessTree") }
            XCTAssertFalse(text.contains("ζωρ"), "a secret crossed in \(call)")
        }
        addTeardownBlock { LoomAccessibilityRole.crossing = nil }
        view.setSecretText("ζωρψιτ", for: "word")
        view.updateNow()
        func walk(_ items: [Any]) {
            for case let item as NSAccessibilityElement in items {
                _ = (item.accessibilityRole(), item.accessibilityLabel(), item.accessibilityValue(), item.accessibilityHelp(), item.accessibilityFrame())
                walk(item.accessibilityChildren() ?? [])
            }
        }
        LoomMacPageView.readsSensitive = { true }
        var heard = false
        for point in [nil] + stride(from: 4.0, to: 200, by: 12).map({ CGPoint(x: 150, y: $0) }) {
            let tree = try XCTUnwrap(view.accessibilityChildren())
            heard = heard || tree.contains { ($0 as? LoomAccessibilityElement)?.accessibilityValue() as? String == "ζωρψιτ" }
            if let point { _ = view.accessibilityHitTest(window.convertPoint(toScreen: view.convert(point, to: nil))) }
        }
        walk(view.accessibilityChildren() ?? [])
        XCTAssertTrue(heard)
        XCTAssertTrue(calls.isSuperset(of: ["accessTree", "loom_page_observe"]), "\(calls)")
    }

    func testAnElementHeldAfterItsPageBecameUnreadableReadsNothing() throws {
        let view = openPage(document: try LoomCompiler.compile("""
        state pick = 0
        state count = 0
        VStack {
            Button { Text("Pin") Text("").secretText("word") }.onTap { count = count + 1 }
            Text("Read [Terms](terms)").markdown().onLink { count = count + 1 }
            Segments(titles: ["One", "Two"], binding: $pick)
        }
        """), frame: frame, trust: .app)
        keepWindow(view)
        view.setSecretText("ζωρψιτ", for: "word")
        view.updateNow()
        func all(_ items: [Any]) -> [NSAccessibilityElement] {
            items.compactMap { $0 as? NSAccessibilityElement }.flatMap { [$0] + all($0.accessibilityChildren() ?? []) }
        }
        LoomMacPageView.readsSensitive = { true }
        let held = all(view.accessibilityChildren() ?? [])
        let spoken = held.map { $0.accessibilityLabel() ?? "" }
        XCTAssertTrue(spoken.contains("Pin") && spoken.contains("Terms") && spoken.contains("Two"))
        var calls: [String] = []
        LoomAccessibilityRole.crossing = { call, _ in calls.append("\(call)") }
        addTeardownBlock { LoomAccessibilityRole.crossing = nil }

        LoomMacPageView.readsSensitive = { false }
        XCTAssertFalse(held.isEmpty)
        for element in held {
            XCTAssertTrue(element.accessibilityLabel() == nil)
            XCTAssertTrue(element.accessibilityValue() == nil)
            XCTAssertTrue(element.accessibilityHelp() == nil)
            XCTAssertTrue(element.accessibilityChildren()?.isEmpty != false)
            XCTAssertTrue((element as? LoomAccessibilityElement)?.accessibilityCustomActions() == nil)
            XCTAssertEqual(element.accessibilityFrame(), .zero)
            XCTAssertFalse(element.isAccessibilityEnabled())
            XCTAssertFalse(element.accessibilityPerformPress())
        }
        XCTAssertEqual(calls, [])
        XCTAssertEqual(view.runtime.value(of: "count"), .int(0))
        XCTAssertEqual(all(view.accessibilityChildren() ?? []).map { $0.accessibilityLabel() ?? "" }, spoken)
        let unread = try XCTUnwrap(held.compactMap { $0 as? LoomAccessibilityElement }.first { $0.rustItem?.sensitive == true })
        XCTAssertEqual(unread.accessibilityRole(), .unknown)
        XCTAssertNil(unread.accessibilityLabel())
        XCTAssertNil(unread.accessibilityValue())
        XCTAssertNil(unread.accessibilityHelp())
        XCTAssertFalse(unread.isAccessibilityEnabled())
    }

    func testARowTheHostDoesNotOfferIsLeftOutAndASearchFieldStandsAsItsOwnParts() throws {
        let view = openPage(document: try LoomCompiler.compile("""
        state name = ""
        VStack {
            Text("Above")
            Button("Row") {}.id("late")
            SearchField("Search", text: $name).id("find")
        }
        """), frame: frame, trust: .app)
        keepWindow(view)
        var includes = false
        view.hostAccessibilityChildren = { fallback in
            fallback()?.filter { includes || ($0 as? LoomAccessibilityElement)?.accessibilityLabel() != "Row" }
        }
        view.updateNow()
        func told() -> [Any] { view.accessibilityChildren() ?? [] }
        func labels(_ items: [Any]) -> [String] { items.compactMap { ($0 as? LoomAccessibilityElement)?.accessibilityLabel() } }
        XCTAssertEqual(labels(told()), ["Above", "Search"])
        includes = true
        XCTAssertEqual(labels(told()), ["Above", "Row", "Search"])
        XCTAssertNil(view.nativeView(id: "find"))
        XCTAssertGreaterThan(told().count, 2)
        XCTAssertTrue(told().allSatisfy { $0 is LoomAccessibilityElement })
    }

    func testAPressAndAnAdjustAreOfferedByControlsLinksAndTrustedActions() throws {
        func offered(_ source: String, trust: LoomTrust) throws -> (press: Bool, adjust: Bool) {
            let view = try rendered("""
            state v = 0.5
            state pick = 1
            state on = false
            VStack { \(source).id("view") }
            """, width: 320, height: 480, trust: trust)
            let target = try XCTUnwrap(view.element(id: "view"))
            guard let spoken = spokenElement(view, of: target) else { return (false, false) }
            return (spoken.isAccessibilitySelectorAllowed(#selector(LoomAccessibilityElement.accessibilityPerformPress)),
                    spoken.isAccessibilitySelectorAllowed(#selector(LoomAccessibilityElement.accessibilityPerformIncrement)))
        }
        for (source, trusted, others) in [
            ("Rect()", false, false), ("Rect().onTap { on = true }", true, true), (#"Button("Go") { }.disabled(true)"#, false, false),
            (#"Text("[Terms](terms)").markdown()"#, true, true), (#"Text("Read [Terms](terms)").markdown()"#, false, false),
            (#"Text("[Terms](terms)").markdown().disabled(true)"#, false, false),
            ("Rect().onAccessibilityPress { on = true }", true, false), ("Rect().onAccessibilityPress { on = true }.disabled(true)", false, false),
            ("Rect().onTap { on = true }.onAccessibilityPress { on = true }.disabled(true)", false, true),
        ] {
            XCTAssertEqual(try offered(source, trust: .app).press, trusted, source)
            XCTAssertEqual(try offered(source, trust: .user).press, others, source)
        }
        let adjustable = "Rect().accessibilityAdjustable(increment: { v = 1 }, decrement: { v = 0 })"
        for (source, adjusts) in [
            ("Slider(v)", false), ("Slider(value: $v)", true), ("Slider(v).onChange { v = newValue }", true), ("Slider(value: $v).disabled(true)", false),
            ("Slider(value: $v).onTap { }.disabled(true)", false), (#"StepSlider(value: pick, steps: ["S", "M"])"#, false),
            (#"StepSlider(value: pick, steps: ["S", "M"]).onChange { pick = newValue }"#, true), ("Rect()", false), ("Toggle($on)", false),
            (adjustable, true), (adjustable + ".disabled(true)", false),
        ] {
            XCTAssertEqual(try offered(source, trust: .app).adjust, adjusts, source)
        }
    }

    func testAPageWithSpoilersKeepsItsRightsAndActions() throws {
        let frame = CGRect(x: 0, y: 0, width: 300, height: 400)
        let view = shown(try openPage("""
        state count = 0
        state v = 0.5
        state name = "Old"
        VStack {
            Button("Add") { count = count + 1 }.id("add")
            Slider(value: $v, step: 0.1).id("slider")
            Button("Row") { }.accessibilityAction([name]) { count = count + 10 }.id("row")
            Button("Card") { count = count + 100 }.accessibility(role: "sensitive")
            Button("Off") { count = count + 1000 }.disabled(true).id("off")
            Rect().frame(width: 40, height: 40).particles(style: "spoiler", stationary: true, revealed: false)
        }
        """, width: frame.width, height: frame.height, trust: .app))
        XCTAssertTrue(view.isLive)
        func spoken(_ id: String) throws -> LoomAccessibilityElement {
            let target = try XCTUnwrap(view.element(id: id))
            return try XCTUnwrap(spokenElement(view, of: target))
        }
        XCTAssertFalse((view.accessibilityChildren() ?? []).contains { ($0 as? LoomAccessibilityElement)?.accessibilityLabel() == "Card" })
        XCTAssertFalse(try spoken("off").accessibilityPerformPress())
        let add = try spoken("add")
        XCTAssertTrue(add.accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "count"), .int(1))
        XCTAssertTrue(add.accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "count"), .int(2))

        let slider = try spoken("slider")
        XCTAssertTrue(slider.accessibilityPerformIncrement())
        XCTAssertTrue(slider.accessibilityPerformIncrement())
        XCTAssertEqual(view.runtime.value(of: "v")?.asDouble ?? 0, 0.7, accuracy: 1e-9)
        XCTAssertEqual(try spoken("slider").accessibilityCustomActions()?.map(\.name), ["Up", "Down"])

        let old = try XCTUnwrap(spoken("row").accessibilityCustomActions()?.first?.handler)
        set(view, "name", .string("New"))
        XCTAssertFalse(old())
        XCTAssertFalse(add.accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "count"), .int(2))
    }

    func testReadingAnAccessibleGroupPreservesItsParentLinksAndHitTargets() throws {
        let view = openPage(document: try LoomCompiler.compile("""
        state pick = 1
        VStack {
            VStack {
                Segments(titles: ["One", "Two"], binding: $pick)
                Text("Read [Terms](terms)").markdown().onLink { emit("link") }
            }.accessibility("Box", role: "groupWithChildren")
            Button("Send") {}
        }
        """), frame: frame, trust: .app)
        let window = keepWindow(view)
        view.updateNow()
        let tree = try XCTUnwrap(view.accessibilityChildren()).compactMap { $0 as? LoomAccessibilityElement }
        let group = try XCTUnwrap(tree.first)
        let parts = try XCTUnwrap(group.accessibilityChildren()).compactMap { $0 as? LoomAccessibilityElement }
        let full = tree + parts
        XCTAssertEqual(full.count, 4)
        XCTAssertEqual(parts.count, 2)
        XCTAssertTrue(parts.allSatisfy { $0.accessibilityParent() as AnyObject? === group })
        XCTAssertTrue(view.spokenParts.values.contains { $0.segment != nil })
        XCTAssertTrue(view.spokenParts.values.contains { $0.link != nil })
        let names = full.map { $0.accessibilityLabel() }
        XCTAssertEqual(view.accessibilityChildren()?.compactMap { ($0 as? LoomAccessibilityElement)?.accessibilityLabel() }, tree.compactMap { $0.accessibilityLabel() })
        var struck = Set<UInt64>()
        for x in stride(from: 10.0, to: 300, by: 20) {
            for y in stride(from: 4.0, to: 200, by: 8) {
                let point = window.convertPoint(toScreen: view.convert(CGPoint(x: x, y: y), to: nil))
                if let hit = view.accessibilityHitTest(point) as? LoomAccessibilityElement, let key = hit.rustItem?.identity { struck.insert(key) }
            }
        }
        for index in full.indices where names[index] != "Box" {
            XCTAssertTrue(struck.contains(try XCTUnwrap(full[index].rustItem?.identity)))
        }
    }

    func testASecretTextIsHeardWholeAndIsNeverHandedToRust() throws {
        let slots = ["padded", "blank", "second", "chevron", "arrow", "marked"]
        let rows = [("blankRow", "blank"), ("row", "padded"), ("chevronRow", "chevron"), ("arrowRow", "arrow"), ("markedRow", "marked")]
        let frame = CGRect(x: 0, y: 0, width: 400, height: 400)
        let view = openPage(document: try LoomCompiler.compile("""
        state name = ""
        VStack {
            \(rows.map { "HStack { Text(\"Phrase\"); Text(\"\").secretText(\"\($0.1)\") }.onTap { }.id(\"\($0.0)\")" }.joined(separator: "; "))
            HStack { Text("").secretText("padded"); Text("").secretText("second") }.onTap { }.id("two")
            \(slots.map { "Text(\"\").secretText(\"\($0)\").id(\"\($0)\")" }.joined(separator: "; "))
            TextField("Extra", text: $name)
        }
        """), context: native, frame: frame, trust: .app)
        keepWindow(view)
        let marked = "\u{03B6}\u{E000}0.0\u{E001}\u{03C9}"
        for (slot, secret) in ["padded": " \n\u{00A0}ζωρ\u{200B} ", "blank": " \n ", "second": "ψιτ", "chevron": " ψιτ › ", "arrow": "›", "marked": marked] { view.setSecretText(secret, for: slot) }
        view.updateNow()
        var calls: Set<String> = []
        LoomAccessibilityRole.crossing = { call, text in
            calls.insert("\(call)")
            if text.contains("accessTree") { calls.insert("accessTree") }
            XCTAssertFalse(text.unicodeScalars.contains { (0x370...0x3FF).contains($0.value) }, "a secret crossed in \(call)")
        }
        addTeardownBlock { LoomAccessibilityRole.crossing = nil }
        func heard(_ id: String, sensitive: Bool) throws -> [String] {
            LoomMacPageView.readsSensitive = { sensitive }
            guard let row = spokenElement(view, where: { $0.style.id == id }), let info = row.rustInfo else { return ["", ""] }
            guard case let .text(value) = info.value else { return [info.label, ""] }
            return [info.label, value]
        }
        let expected = ["padded": ["ζωρ", "ζωρ"], "blank": ["", ""], "chevron": ["ψιτ ›", "ψιτ ›"], "marked": [marked, marked],
                        "blankRow": ["Phrase", ""], "row": ["Phrase", "ζωρ"], "chevronRow": ["Phrase", "ψιτ ›"], "arrowRow": ["Phrase", "›"],
                        "markedRow": ["Phrase", marked], "two": ["ζωρ", "ψιτ"]]
        for (id, words) in expected { XCTAssertEqual(try heard(id, sensitive: true), words, id) }
        XCTAssertTrue(calls.contains("accessTree"), "\(calls)")
        for id in expected.keys { XCTAssertFalse(try heard(id, sensitive: false).joined().unicodeScalars.contains { (0x370...0x3FF).contains($0.value) }, id) }
    }

    func testAQueryThatArrivesWhileThePageIsBusyIsAnsweredFromTheLastTree() throws {
        final class Probe { var look: (() -> Void)? }
        let probe = Probe()
        let libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "", functions: [LoomFunction("look", ["value"], access: .app, summary: "")])])
        libraries.implement("probe.look") { args in probe.look?(); return args.first ?? .null }
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.libraries = libraries
        let view = openPage(document: try LoomCompiler.compile("""
        import probe
        state taps = 0
        VStack {
            Text(probe.look("Taps \\(taps)"))
            Button("Add") { taps = taps + 1 }
        }
        """, libraries: libraries, trust: .app), context: context, frame: frame, trust: .app)
        keepWindow(view)
        view.updateNow()
        func children() -> [LoomAccessibilityElement] { (view.accessibilityChildren() ?? []).compactMap { $0 as? LoomAccessibilityElement } }
        XCTAssertEqual(children().map { $0.accessibilityLabel() }, ["Taps 0", "Add"])
        var during: [(labels: [String?], presses: Bool)] = []
        probe.look = {
            let held = children()
            during.append((held.map { $0.accessibilityLabel() }, held.last?.accessibilityPerformPress() == true))
        }
        set(view, "taps", .int(1))
        probe.look = nil
        XCTAssertEqual(during.first?.labels, ["Taps 0", "Add"])
        XCTAssertEqual(during.first?.presses, false)
        XCTAssertEqual(children().map { $0.accessibilityLabel() }, ["Taps 1", "Add"])
    }

    func testAPageThatStopsAnsweringKeepsItsLastTreeWithoutActions() throws {
        let view = openPage(document: try LoomCompiler.compile("""
        VStack {
            Button("Open") {}
            Text("Title")
        }
        """), frame: frame, trust: .app)
        let window = keepWindow(view)
        view.updateNow()
        func children() -> [LoomAccessibilityElement] { (view.accessibilityChildren() ?? []).compactMap { $0 as? LoomAccessibilityElement } }
        XCTAssertEqual(children().map { $0.accessibilityLabel() }, ["Open", "Title"])
        let open = try XCTUnwrap(children().first), press = #selector(LoomAccessibilityElement.accessibilityPerformPress)
        XCTAssertTrue(open.isAccessibilitySelectorAllowed(press))
        XCTAssertTrue(loom_bridge_free(try XCTUnwrap(view.runtime.handle).id))
        XCTAssertNil(view.session.handle?.observe([.string("revision")]))
        XCTAssertEqual(children().map { $0.accessibilityLabel() }, ["Open", "Title"])
        XCTAssertFalse(open.isAccessibilitySelectorAllowed(press))
        XCTAssertFalse(open.accessibilityPerformPress())
        XCTAssertNil(open.accessibilityCustomActions())
        XCTAssertEqual(open.accessibilityFrame(), .zero)
        XCTAssertTrue(view.accessibilityHitTest(window.convertPoint(toScreen: view.convert(CGPoint(x: 150, y: 100), to: nil))) as? LoomMacPageView === view)
        LoomMacPageView.readsSensitive = { false }
        XCTAssertEqual(children().count, 0)
        XCTAssertTrue(view.spokenParts.isEmpty)
    }

    func testAViewNothingPresentsDrawsNothingAndTellsNoStaleTree() throws {
        for rendersLive in [true, false] {
            let view = openPage(document: try LoomCompiler.compile("""
            state count = 0
            VStack {
                Rect().frame(width: 40, height: 40).particles(style: "spoiler", stationary: true, revealed: false)
                Button("Count \\(count)") { count = count + 1 }
            }
            """), frame: frame, trust: .app, rendersInitially: rendersLive)
            let window = keepWindow(view)
            view.updateNow()
            if rendersLive {
                XCTAssertEqual(view.accessibilityChildren()?.compactMap { ($0 as? LoomAccessibilityElement)?.accessibilityLabel() }, ["Count 0"])
                view.runtime.set("count", .int(1))
                view.updateNow()
            }
            view.page?.close()
            XCTAssertFalse(view.isLive)
            XCTAssertTrue(view.subviews.allSatisfy { $0.isHidden || $0.frame.isEmpty })
            XCTAssertTrue(view.layer?.sublayers?.allSatisfy { $0.isHidden || $0.opacity == 0 || $0.sublayers?.isEmpty != false && $0.contents == nil } != false)
            XCTAssertEqual(view.accessibilityChildren()?.count, 0)
            XCTAssertNil(view.accessibilityHitTest(window.convertPoint(toScreen: view.convert(CGPoint(x: 150, y: 100), to: nil))) as? LoomAccessibilityElement)
        }
    }

    func testAPageWithParticlesIsSpokenAndPressed() throws {
        let view = shown(try openPage("""
        state taps = 0
        VStack {
            Rect().frame(width: 40, height: 40).particles(style: "spoiler", stationary: true, revealed: false)
            Text("Title")
            Button("Open") { taps = taps + 1 }
        }
        """, width: frame.width, height: frame.height, trust: .app))
        XCTAssertTrue(view.isLive)
        let children = try XCTUnwrap(view.accessibilityChildren()).compactMap { $0 as? LoomAccessibilityElement }
        XCTAssertEqual(children.compactMap { $0.accessibilityLabel() }, ["Title", "Open"])
        XCTAssertTrue(try XCTUnwrap(children.last).accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))
        XCTAssertTrue(view.accessibilityChildren()?.last as? LoomAccessibilityElement === children.last)
    }

    func testTheFocusedViewInsideAClosedRowComesFromTheTree() throws {
        do {
            let view = openPage(document: try LoomCompiler.compile("""
            state a = ""
            VStack {
                Rect().frame(width: 40, height: 40).particles(style: "spoiler", stationary: true, revealed: false)
                Button { HStack { Text("Row"); Text("Note").focusable(true).id("note") } }
                Button { HStack { Text("Typed"); TextField("Extra", text: $a).id("typed").frame(width: 80) } }
            }
            """), frame: frame, trust: .app)
            keepWindow(view)
            view.updateNow()
            XCTAssertTrue(view.isLive)
            for (id, label, row) in [("note", "Note", "Row"), ("typed", "Extra", "Typed")] {
                if id == "typed" { XCTAssertTrue(view.focusField(id: id)) }
                else { try XCTUnwrap(spokenElement(view, where: { $0.style.id == id })).setAccessibilityFocused(true) }
                view.updateNow()
                let focused = try XCTUnwrap(view.accessibilityFocusedUIElement as? LoomAccessibilityElement)
                XCTAssertEqual(focused.accessibilityLabel(), label)
                let parent = try XCTUnwrap(focused.accessibilityParent() as? LoomAccessibilityElement)
                XCTAssertEqual(parent.accessibilityLabel(), row)
                XCTAssertTrue(parent.accessibilityChildren()?.first as? LoomAccessibilityElement === focused)
            }
        }
    }
}
