import AppKit
import XCTest
@testable import LoomCompiler
import LoomCore
@testable import LoomUI

final class AccessibilityLabelTests: XCTestCase {
    func testDirectPageSelectionAndMenuFollowTheDisplayedText() throws {
        let document = try LoomCompiler.compile("""
            state body = "alpha bravo gamma"
            Text(body).font(size: 14).selectable().id("body")
            """)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.platform.directPage = "select"
        let app = LoomApplicationPage(id: "select", document: document, context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 260, height: 80), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        let window = NSWindow(contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { app.page?.close(); window.close() }
        app.startSources()
        host.layoutSubtreeIfNeeded()
        let row = try XCTUnwrap(host.accessibilityChildren()?.first as? LoomAccessibilityElement)
        let item = try XCTUnwrap(row.rustItem)
        var geometry = host.session.handle?.observe([.string("linkFrame"), .int(Int(truncatingIfNeeded: item.revision)),
            .int(Int(item.instance)), .int(6), .int(11)])
        let word = try XCTUnwrap(geometry?.rect())
        XCTAssertGreaterThan(word.width, 10)
        let frame = host.convert(word.offsetBy(dx: host.convert(window.convertFromScreen(row.accessibilityFrame()), from: nil).minX,
                                             dy: host.convert(window.convertFromScreen(row.accessibilityFrame()), from: nil).minY), to: nil)
        let click = try XCTUnwrap(NSEvent.mouseEvent(with: .leftMouseDown, location: CGPoint(x: frame.midX, y: frame.midY),
            modifierFlags: [], timestamp: 1, windowNumber: window.windowNumber, context: nil, eventNumber: 1, clickCount: 2, pressure: 1))
        host.mouseDown(with: click)
        host.mouseUp(with: click)
        host.layoutSubtreeIfNeeded()
        var reply = host.session.handle?.observe([.string("selectionCopy")])
        XCTAssertEqual(reply?.text(), "bravo")
        XCTAssertEqual(host.menu(for: click)?.items.map(\.action), [#selector(host.copy(_:))])
        app.set(["body": .string("replacement")])
        host.layoutSubtreeIfNeeded()
        XCTAssertNil(host.menu(for: click))
    }

    func testDirectPageNamesASearchField() throws {
        let document = try LoomCompiler.compile("""
            state query = ""
            VStack {
                SearchField("Find", text: $query).frame(width: 200, height: 30)
                TextField("Name", text: $query).frame(width: 200, height: 30)
            }
            """)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.platform.directPage = "fields"
        let app = LoomApplicationPage(id: "fields", document: document, context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 260, height: 120), trust: .app)
        defer { app.page?.close() }
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        app.startSources()
        host.updateNow()
        let rows = try XCTUnwrap(host.accessibilityChildren() as? [LoomAccessibilityElement])
        XCTAssertEqual(rows.map { $0.accessibilityRole() }, [.textField, .textField])
        XCTAssertEqual(rows.map { $0.accessibilitySubrole() }, [.searchField, nil])
    }

    func testDirectPageLinksPerformTheirOwnActionAndExpireWithTheText() throws {
        let document = try LoomCompiler.compile("""
            state message = "[One](first) or [Two](second)"
            state opened = ""
            Text(message).markdown().onLink { opened = url }
            """)
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.platform.directPage = "links"
        let app = LoomApplicationPage(id: "links", document: document, context: context, initialState: [:],
                                      frame: CGRect(x: 0, y: 0, width: 260, height: 80), trust: .app)
        let host = try XCTUnwrap(app.platformView as? LoomMacPageView)
        let window = NSWindow(contentRect: host.frame, styleMask: .borderless, backing: .buffered, defer: true)
        window.isReleasedWhenClosed = false
        window.contentView = host
        defer { app.page?.close(); window.close() }
        app.startSources()
        host.layoutSubtreeIfNeeded()
        let row = try XCTUnwrap(host.accessibilityChildren()?.first as? LoomAccessibilityElement)
        let links = try XCTUnwrap(row.accessibilityChildren() as? [LoomAccessibilityElement])
        XCTAssertEqual(links.map { $0.accessibilityLabel() }, ["One", "Two"])
        let second = try XCTUnwrap(links.last)
        XCTAssertEqual(second.accessibilityRole(), .link)
        let frame = second.accessibilityFrame()
        XCTAssertFalse(frame.isEmpty)
        XCTAssertLessThan(try XCTUnwrap(links.first).accessibilityFrame().maxX, frame.minX)
        let spoken = host.accessibilityHitTest(CGPoint(x: frame.midX, y: frame.midY)) as? LoomAccessibilityElement
        XCTAssertEqual(spoken?.accessibilityLabel(), "Two")
        XCTAssertTrue(second.accessibilityPerformPress())
        XCTAssertEqual(host.session.value(of: "opened"), .string("second"))
        app.set(["message": .string("No links")])
        host.layoutSubtreeIfNeeded()
        XCTAssertFalse(second.accessibilityPerformPress())
    }

    func testHeadingDisambiguatesOnlyTheControlAfterIt() throws {
        _ = NSApplication.shared
        let source = """
        state hasHeading = true
        VStack {
            Text("FILES").hidden(!hasHeading)
            Button { Text("Open") }
            Button { Text("Open") }
            Text("Preview").hidden(!hasHeading)
            Button { Text("Close") }
        }
        """
        let frame = CGRect(x: 0, y: 0, width: 160, height: 180)
        let view = openPage(document: try LoomCompiler.compile(source), frame: frame, trust: .app)
        let window = makeWindow(view, frame: frame)
        defer { window.close() }
        view.updateNow()
        func buttonLabels() -> [String] {
            (view.accessibilityChildren() ?? []).compactMap { item in
                guard let element = item as? NSAccessibilityElement, element.accessibilityRole() == .button else { return nil }
                return element.accessibilityLabel()
            }
        }
        XCTAssertEqual(buttonLabels(), ["Files, Open", "Open", "Close"])
        view.runtime.set("hasHeading", .bool(false))
        view.updateNow()
        XCTAssertEqual(buttonLabels(), ["Open", "Open", "Close"])
    }

    func testMarkdownLinksFollowTheCurrentTextOnAnExistingAccessibilityElement() throws {
        _ = NSApplication.shared
        let source = """
        state message = " [Guide](guide) "
        state opened = ""
        VStack {
            Text(message).markdown().onLink { opened = url }
            Text("[More](details)").markdown().onTap { opened = "row" }.onLink { opened = url }
        }
        """
        let frame = CGRect(x: 0, y: 0, width: 320, height: 100)
        let view = openPage(document: try LoomCompiler.compile(source), frame: frame, trust: .app)
        let window = makeWindow(view, frame: frame)
        defer { window.close() }
        view.updateNow()
        let rows = try XCTUnwrap(view.accessibilityChildren() as? [LoomAccessibilityElement])
        XCTAssertEqual(rows.count, 2)
        let tappable = try XCTUnwrap(rows.last)
        XCTAssertEqual(tappable.accessibilityRole(), .group)
        let link = try XCTUnwrap(tappable.accessibilityChildren()?.first as? LoomAccessibilityElement)
        XCTAssertTrue(link.accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "opened"), .string("details"))
        XCTAssertTrue(tappable.accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "opened"), .string("row"))

        let row = try XCTUnwrap(rows.first)
        XCTAssertEqual(row.accessibilityRole(), .link)
        XCTAssertEqual(row.accessibilityLabel(), "Guide")
        XCTAssertNil(row.accessibilityChildren())
        XCTAssertTrue(row.accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "opened"), .string("guide"))

        view.runtime.set("message", .string("📚 **Read** [A](first) or [東京](second)"))
        _ = view.runtime.flush()
        XCTAssertEqual(row.accessibilityRole(), .group)
        XCTAssertEqual(row.accessibilityLabel(), "📚 Read A or 東京")
        XCTAssertNil(row.accessibilityValue())
        let links = try XCTUnwrap(row.accessibilityChildren() as? [LoomAccessibilityElement])
        XCTAssertEqual(links.compactMap { $0.accessibilityLabel() }, ["A", "東京"])
        XCTAssertEqual(links.compactMap { $0.link?.range }, [NSRange(location: 8, length: 1), NSRange(location: 13, length: 2)])
        view.updateNow()
        XCTAssertTrue((view.accessibilityChildren()?.first as? LoomAccessibilityElement)?.accessibilityChildren()?.first as? LoomAccessibilityElement === links.first)
        XCTAssertTrue(try XCTUnwrap(links.last).accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "opened"), .string("second"))

        view.runtime.set("message", .string("**Done**"))
        view.updateNow()
        XCTAssertEqual(row.accessibilityRole(), .staticText)
        XCTAssertFalse(try XCTUnwrap(links.first).accessibilityPerformPress())
        XCTAssertEqual(row.accessibilityLabel(), "Done")
        XCTAssertEqual(row.accessibilityValue() as? String, "Done")
        XCTAssertNil(row.accessibilityChildren())
    }

    private func elements(_ source: String) throws -> (LoomMacPageView, [LoomAccessibilityElement]) {
        _ = NSApplication.shared
        let frame = CGRect(x: 0, y: 0, width: 320, height: 200)
        let view = openPage(document: try LoomCompiler.compile(source), frame: frame, trust: .app)
        let window = makeWindow(view, frame: frame)
        addTeardownBlock { window.close() }
        view.updateNow()
        return (view, (view.accessibilityChildren() ?? []).compactMap { $0 as? LoomAccessibilityElement })
    }

    func testVoiceOverOffersTheSwipeActionsOfARow() throws {
        let pin = #".onTap { }.accessibilityAction("Pin") { log = log + ["own"] }"#
        for (row, names, expected) in [
            ("", ["Read", "Pin", "Archive"], ["read", "pin", "archive"]),
            (pin, ["Read", "Archive", "Pin"], ["read", "archive", "own"]),
        ] {
            let (view, items) = try elements("""
            state log = []
            state readID = "read"
            state readTitle = "Read"
            HStack { Text("Anna"); Spacer() }.fillWidth()\(row)
                .reveal(leading: [["id": readID, "title": readTitle]], trailing: [["id": "pin", "title": "Pin"], ["id": "archive", "title": "Archive"]]) { log = log + [action] }
            """)
            let item = try XCTUnwrap(items.first)
            let actions = item.accessibilityCustomActions() ?? []
            XCTAssertEqual(actions.map(\.name), names, row)
            for action in actions { XCTAssertEqual(action.handler?(), true, row) }
            XCTAssertEqual(view.runtime.value(of: "log"), .list(expected.map(Value.string)), row)

            view.runtime.set("readID", .string("readAll"))
            view.updateNow()
            let current = try XCTUnwrap(view.accessibilityChildren()?.first as? LoomAccessibilityElement)
            XCTAssertTrue(current === item)
            let updated = current.accessibilityCustomActions() ?? []
            XCTAssertEqual(updated.map(\.name), names, row)
            XCTAssertEqual(actions.first?.handler?(), false, row)
            XCTAssertEqual(updated.first?.handler?(), true, row)
            XCTAssertEqual(view.runtime.value(of: "log"), .list((expected + ["readAll"]).map(Value.string)), row)
            view.runtime.set("readTitle", .string("Mark all as read"))
            view.updateNow()
            XCTAssertEqual(updated.first?.handler?(), false, row)
            XCTAssertEqual(view.runtime.value(of: "log"), .list((expected + ["readAll"]).map(Value.string)), row)
        }
    }

    func testANamedActionReplacesAHeldSwipeWithTheSameTitle() throws {
        let (view, items) = try elements("""
        state own = false
        state last = ""
        Rect().frame(width: 120, height: 50).onTap { }.accessibility("Chat")
            .accessibilityAction([own ? "Read" : ""]) { last = "named" }
            .reveal(leading: [["id": "read", "title": "Read"]]) { last = "swipe" }
        """)
        let held = try XCTUnwrap(items.first?.accessibilityCustomActions()?.first)
        view.runtime.set("own", .bool(true))
        view.updateNow()
        let current = try XCTUnwrap(items.first?.accessibilityCustomActions()?.first)
        XCTAssertEqual(current.name, held.name)
        XCTAssertEqual(held.handler?(), false)
        XCTAssertEqual(view.runtime.value(of: "last"), .string(""))
        XCTAssertEqual(current.handler?(), true)
        XCTAssertEqual(view.runtime.value(of: "last"), .string("named"))
    }

    func testAViewWithOnlyALabelIsReadUnlessItHoldsReadableViews() throws {
        let (_, items) = try elements("""
        VStack(spacing: 12) {
            ZStack(alignment: .leading) {
                Rect().fill(.track).fillWidth().frame(height: 8)
                Rect().fill(.accent).frame(width: "50%", height: 8)
            }.fillWidth().accessibilityLabel("Progress").accessibilityValue("Step 2 of 4")
            Rect().frame(width: 20, height: 20).onDrag { }.accessibilityLabel("Handle").accessibilityAction("Move up") { }
            VStack { Text("Anna") }.accessibilityLabel("Contact")
            VStack { TimePicker(time: ["hours": 9, "minutes": 30]) }.accessibilityLabel("Alarm")
            \(String(repeating: "VStack { ", count: 30))Text("Deep")\(String(repeating: " }.accessibilityLabel(\"Group\")", count: 30))
        }
        """)
        XCTAssertEqual(items.compactMap { $0.accessibilityLabel() }.filter { !$0.isEmpty }, ["Progress", "Handle", "Anna", "Deep"])
        XCTAssertEqual(items.first?.accessibilityValue() as? String, "Step 2 of 4")
        XCTAssertEqual(items.dropFirst().first?.accessibilityCustomActions()?.map(\.name), ["Move up"])
    }

    func testAnExplicitValueOfATextAndAStepSliderIsRead() throws {
        let (_, items) = try elements("""
        state size = 1
        VStack {
            Text("5").accessibility("Unread", value: "5 messages")
            Text("Agree").accessibility(role: "checkBox", value: true)
            StepSlider(value: size, steps: ["S", "M"]).onChange { size = newValue }.accessibility("Size", value: "13 points")
            Text("Plain")
        }
        """)
        XCTAssertEqual(items.first?.accessibilityLabel(), "Unread")
        XCTAssertEqual(items.first?.accessibilityValue() as? String, "5 messages")
        XCTAssertEqual(items.dropFirst().first?.accessibilityValue() as? Int, 1)
        XCTAssertEqual(items.dropFirst(2).first?.accessibilityValue() as? String, "13 points")
        XCTAssertEqual(items.last?.accessibilityValue() as? String, "Plain")
    }

    func testVoiceOverReadsTheLabelOfSearchAndTokenFields() throws {
        _ = NSApplication.shared
        let source = """
        state query = ""
        state title = "Search members"
        VStack {
            SearchField("Search", text: $query).accessibilityLabel(title).id("search")
            TokenField("Add", text: $query, tokens: []).accessibilityLabel("Recipients").id("tokens")
            SearchField("Find", text: $query).id("plain")
        }
        """
        let frame = CGRect(x: 0, y: 0, width: 320, height: 160)
        let view = openPage(document: try LoomCompiler.compile(source), frame: frame, trust: .app)
        let window = makeWindow(view, frame: frame)
        defer { window.close() }
        view.updateNow()
        func labels() -> [String?] {
            (view.accessibilityChildren() ?? []).map { ($0 as? NSAccessibilityProtocol)?.accessibilityLabel() }
        }
        XCTAssertEqual(labels(), ["Search members", "Recipients", "Find"])
        view.runtime.set("title", .string("Search chats"))
        view.updateNow()
        XCTAssertEqual(labels().first, "Search chats")
        XCTAssertTrue(view.focusField(id: "search"))
        XCTAssertEqual(view.focusedFieldId, "search")
        XCTAssertEqual(labels().first, "Search chats")
    }

    func testVoiceOverPutsTheCursorIntoATextFieldInsteadOfSubmittingIt() throws {
        _ = NSApplication.shared
        let source = """
        state name = ""
        state sent = 0
        state locked = false
        VStack { TextField("Name", text: $name).onTap { sent += 1 }.disabled(locked).id("name") }
        """
        let frame = CGRect(x: 0, y: 0, width: 320, height: 100)
        let view = openPage(document: try LoomCompiler.compile(source), frame: frame, trust: .app)
        let window = makeWindow(view, frame: frame)
        defer { window.close() }
        view.updateNow()
        let field = try XCTUnwrap(view.accessibilityChildren()?.first as? LoomAccessibilityElement)
        XCTAssertEqual(field.accessibilityRole(), .textField)
        field.setAccessibilityFocused(true)
        XCTAssertEqual(view.focusedFieldId, "name")
        XCTAssertTrue(window.makeFirstResponder(nil))
        XCTAssertNil(view.focusedFieldId)
        XCTAssertTrue(field.accessibilityPerformPress())
        XCTAssertEqual(view.focusedFieldId, "name")
        view.runtime.set("locked", .bool(true))
        view.updateNow()
        _ = field.accessibilityPerformPress()
        XCTAssertNil(view.focusedFieldId)
        XCTAssertEqual(view.runtime.value(of: "sent"), .int(0))
    }
}
