import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI

final class HostTextActionTests: OneWindowTestCase {
    private let text = "Ping @alex about the build"
    private let mention = NSRange(location: 5, length: 5)
    private let hotspot = CGRect(x: 250, y: 0, width: 40, height: 16)

    private func makeView(handler: Bool = true, textModifiers: String = "", tappable: Bool = true) throws -> (LoomMacPageView, Element) {
        let string = NSAttributedString(string: text, attributes: [.font: NSFont.systemFont(ofSize: 13), .foregroundColor: NSColor.black])
        let layout = try XCTUnwrap(TextSystem.shapeAttributedText(string, maxWidth: 300, alignment: .leading)).withFixedColors().withActions([
            LoomHostTextAction(range: mention, id: "mention", payload: .record(["peer": .int(42)])),
            LoomHostTextAction(rect: hotspot, id: "copy", payload: .string("code"), cursor: "crosshair", label: "Copy")
        ])
        let registry = LoomHostText()
        let generation = registry.register("body", layout)
        let source = """
        state message = ["spans": [["text": ""]]]
        state count = 0
        state lastPhase = ""
        state action = ""
        state lastPayload = 0
        state rect = []
        state taps = 0
        ZStack(alignment: .topLeading) {
            Text(spans: message.spans).font(size: 13).frame(width: 300).id("t")\(textModifiers)
        }\(tappable ? ".onTap { taps = taps + 1 }" : "")\(handler ? """
        .onTextAction {
                count = count + 1
                lastPhase = phase
                action = id
                lastPayload = payload
                rect = [x, y, width, height]
            }
        """ : "")
        """
        let span: LoomRecord = ["text": .string(text), "host": .string("body"), "gen": .int(Int(generation))]
        let view = openPage(document: try LoomCompiler.compile(source), initialState: ["message": .record(["spans": .list([.record(span)])])],
                            frame: NSRect(x: 0, y: 0, width: 320, height: 80), trust: .app, rendersInitially: false, hostTextRegistry: registry)
        let window = makeWindow(view)
        self.window = window
        view.updateNow()
        let element = try XCTUnwrap(view.element(id: "t"))
        XCTAssertEqual(view.text.box(element, maxWidth: element.frame.width).actions.count, 2)
        return (view, element)
    }

    private func point(_ view: LoomMacPageView, _ element: Element, action index: Int) throws -> CGPoint {
        let local = try XCTUnwrap(view.text.box(element, maxWidth: element.frame.width).actionRects(index).first)
        let frame = view.rect(of: element)
        return CGPoint(x: frame.minX + local.midX, y: frame.minY + local.midY)
    }

    func testTheDrawnWordsOfALabelledRowWithOnlyActionsStayInSwift() throws {
        let (view, _) = try makeView(textModifiers: ".accessibilityLabel(\"Named\")", tappable: false)
        var requests: [String] = []
        LoomAccessibilityRole.crossing = { call, sent in if "\(call)" == "loom_page_observe", sent.contains("accessTree") { requests.append(sent) } }
        defer { LoomAccessibilityRole.crossing = nil }
        for calls in [2, 1] {
            requests = []
            let tree = try XCTUnwrap(view.accessibilityChildren() as? [LoomAccessibilityElement])
            XCTAssertEqual(requests.count, calls)
            XCTAssertFalse(requests.contains { $0.contains("@alex") })
            XCTAssertEqual(tree.map { $0.accessibilityLabel() }, ["Named"])
            XCTAssertEqual(tree.map { $0.accessibilityRole() }, [.group])
        }
    }

    func testARangeActionTapsWithItsIdPayloadAndRect() throws {
        let (view, element) = try makeView()
        let p = try point(view, element, action: 0)
        var pointer = try XCTUnwrap(view.session.handle?.observe([.string("pointer"), .double(p.x), .double(p.y), .bool(false)]))
        _ = try XCTUnwrap(pointer.byte())
        XCTAssertEqual(try XCTUnwrap(pointer.integer(4)), 1)
        click(view, p)
        XCTAssertEqual(view.runtime.value(of: "count"), .int(1))
        XCTAssertEqual(view.runtime.value(of: "lastPhase"), .string("tap"))
        XCTAssertEqual(view.runtime.value(of: "action"), .string("mention"))
        XCTAssertEqual(view.runtime.value(of: "lastPayload"), .record(["peer": .int(42)]))
        let rect = try XCTUnwrap(view.runtime.value(of: "rect")?.asList).compactMap { $0.asDouble }
        let expected = try XCTUnwrap(view.text.box(element, maxWidth: element.frame.width).actionRects(0).first)
        XCTAssertEqual(rect, [expected.minX, expected.minY, expected.width, expected.height].map(Double.init))
        XCTAssertGreaterThan(expected.minX, 10)
        XCTAssertGreaterThan(expected.width, 10)
    }

    func testAHotspotRectTakesItsOwnCursorAndTap() throws {
        let (view, element) = try makeView()
        let p = try point(view, element, action: 1)
        var pointer = try XCTUnwrap(view.session.handle?.observe([.string("pointer"), .double(p.x), .double(p.y), .bool(false)]))
        _ = try XCTUnwrap(pointer.byte())
        XCTAssertEqual(try XCTUnwrap(pointer.integer(4)), 7)
        click(view, p)
        XCTAssertEqual(view.runtime.value(of: "action"), .string("copy"))
        XCTAssertEqual(view.runtime.value(of: "lastPayload"), .string("code"))
        let rect = try XCTUnwrap(view.runtime.value(of: "rect")?.asList).compactMap { $0.asDouble }
        XCTAssertEqual(rect, [250, 0, 40, 16])
    }

    func testPlainTextOutsideTheActionsStaysInert() throws {
        let (view, element) = try makeView()
        let frame = view.rect(of: element)
        let p = CGPoint(x: frame.minX + 3, y: frame.midY)
        XCTAssertNil(view.session.handle?.observe([.string("inlineAction"), .double(p.x), .double(p.y)]))
        click(view, p)
        XCTAssertEqual(view.runtime.value(of: "count"), .int(0))
    }

    func testHoverEntersAndExitsOncePerAction() throws {
        let (view, element) = try makeView()
        let p = try point(view, element, action: 0)
        view.mouseMoved(with: event(view, .mouseMoved, p))
        XCTAssertEqual(view.runtime.value(of: "lastPhase"), .string("enter"))
        view.mouseMoved(with: event(view, .mouseMoved, CGPoint(x: p.x + 1, y: p.y)))
        XCTAssertEqual(view.runtime.value(of: "count"), .int(1))
        view.mouseMoved(with: event(view, .mouseMoved, try point(view, element, action: 1)))
        XCTAssertEqual(view.runtime.value(of: "count"), .int(3))
        XCTAssertEqual(view.runtime.value(of: "lastPhase"), .string("enter"))
        XCTAssertEqual(view.runtime.value(of: "action"), .string("copy"))
        view.mouseMoved(with: event(view, .mouseMoved, CGPoint(x: -1, y: -1)))
        XCTAssertEqual(view.runtime.value(of: "count"), .int(4))
        XCTAssertEqual(view.runtime.value(of: "lastPhase"), .string("exit"))
        XCTAssertEqual(view.runtime.value(of: "action"), .string("copy"))
    }

    func testARightClickOnAnActionSendsMenuWithTheEvent() throws {
        let (view, element) = try makeView()
        let p = try point(view, element, action: 0)
        XCTAssertTrue(view.opensMenu(event(view, .rightMouseDown, p)))
        XCTAssertEqual(view.runtime.value(of: "lastPhase"), .string("menu"))
        XCTAssertEqual(view.runtime.value(of: "action"), .string("mention"))
    }

    func testSelectionMenuWinsOverASelectedActionOnly() throws {
        let (view, element) = try makeView(textModifiers: ".selectable()")
        let point = try point(view, element, action: 0)
        var menu: LoomTextMenu?
        var context = LoomUIContext(theme: view.theme, localize: { $0 })
        context.textMenu = { _, request in menu = request }
        view.update(theme: context)
        let path = Value.list(sequence(first: element, next: \.parent).reversed().flatMap { [Value.int(Int($0.node)), .int(0), .null] })
        XCTAssertNotNil(view.session.request([.string("markText"), path, .list([.int(-4), .int(0), .int(0), .list([.int(mention.location), .int(NSMaxRange(mention))]), .null])]))
        XCTAssertTrue(view.opensMenu(event(view, .rightMouseDown, point)))
        XCTAssertEqual(menu?.selectionRange, mention)
        XCTAssertEqual(view.runtime.value(of: "count"), .int(0))
        view.clearTextSelection(inID: "t")
        XCTAssertTrue(view.opensMenu(event(view, .rightMouseDown, point)))
        XCTAssertEqual(view.runtime.value(of: "count"), .int(1))
    }

    func testAccessibilityExposesEveryActionAsAPressableLink() throws {
        let (view, element) = try makeView()
        XCTAssertNotNil(view.text.box(element, maxWidth: element.frame.width).key.host)
        let parent = try XCTUnwrap((view.accessibilityChildren() as? [LoomAccessibilityElement])?.first { $0.accessibilityLabel() == text })
        let children = try XCTUnwrap(parent.accessibilityChildren() as? [LoomAccessibilityElement])
        XCTAssertEqual(children.map { $0.accessibilityLabel() }, ["@alex", "Copy"])
        XCTAssertEqual(children.map { $0.accessibilityRole() }, [.link, .link])
        XCTAssertTrue(children[1].accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "lastPhase"), .string("tap"))
        XCTAssertEqual(view.runtime.value(of: "action"), .string("copy"))
        XCTAssertTrue(children[0].accessibilityPerformShowMenu())
        XCTAssertEqual(view.runtime.value(of: "lastPhase"), .string("menu"))
        XCTAssertEqual(view.runtime.value(of: "action"), .string("mention"))
    }

    func testTheTreeListsEveryActionUnderTheHostedText() throws {
        let (view, _) = try makeView(tappable: false)
        func find(_ items: [Any]) -> LoomAccessibilityElement? {
            for case let item as LoomAccessibilityElement in items {
                if item.accessibilityLabel() == self.text, item.link == nil { return item }
                if let found = find(item.accessibilityChildren() ?? []) { return found }
            }
            return nil
        }
        let window = makeWindow(view, frame: view.frame)
        defer { window.close() }
        view.updateNow()
        XCTAssertEqual(view.isLive, true)
        let text = try XCTUnwrap(find(view.accessibilityChildren() ?? []))
        XCTAssertEqual(text.accessibilityRole(), .group)
        XCTAssertEqual(text.accessibilityLabel(), "Ping @alex about the build")
        let children = try XCTUnwrap(text.accessibilityChildren() as? [LoomAccessibilityElement])
        XCTAssertEqual(children.map { $0.accessibilityLabel() }, ["@alex", "Copy"])
        XCTAssertEqual(children.map { $0.accessibilityRole() }, [.link, .link])
        XCTAssertTrue(children[1].accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "action"), .string("copy"))
    }

    func testAccessibilityDoesNotRunTheActionsOfDisabledText() throws {
        let (view, element) = try makeView(textModifiers: ".disabled(true)")
        let parent = try XCTUnwrap((view.accessibilityChildren() as? [LoomAccessibilityElement])?.first { $0.accessibilityLabel() == text })
        let children = try XCTUnwrap(parent.accessibilityChildren() as? [LoomAccessibilityElement])
        XCTAssertFalse(children[1].accessibilityPerformPress())
        XCTAssertFalse(children[0].accessibilityPerformShowMenu())
        XCTAssertFalse(children[0].isAccessibilityEnabled())
        XCTAssertEqual(view.runtime.value(of: "count"), .int(0))
    }

    func testAccessibilityDoesNotOpenTheLinkOfDisabledText() throws {
        _ = NSApplication.shared
        let source = """
        state opened = ""
        VStack { Text("[Terms](terms)").markdown().disabled(true).onLink { opened = url } }
        """
        let frame = CGRect(x: 0, y: 0, width: 320, height: 100)
        let view = openPage(document: try LoomCompiler.compile(source), frame: frame, trust: .app)
        let window = makeWindow(view, frame: frame)
        self.window = window
        view.updateNow()
        let link = try XCTUnwrap(view.accessibilityChildren()?.first as? LoomAccessibilityElement)
        XCTAssertEqual(link.accessibilityRole(), .link)
        XCTAssertFalse(link.isAccessibilityEnabled())
        XCTAssertFalse(link.accessibilityPerformPress())
        XCTAssertEqual(view.runtime.value(of: "opened"), .string(""))
    }

    func testActionsNeedAHandler() throws {
        let (view, element) = try makeView(handler: false)
        let p = try point(view, element, action: 0)
        XCTAssertNil(view.session.handle?.observe([.string("inlineAction"), .double(p.x), .double(p.y)]))
        XCTAssertEqual(view.runtime.value(of: "count"), .int(0))
        var pointer = try XCTUnwrap(view.session.handle?.observe([.string("pointer"), .double(p.x), .double(p.y), .bool(false)]))
        _ = try XCTUnwrap(pointer.byte())
        XCTAssertNotEqual(try XCTUnwrap(pointer.integer(4)), 7)
        let (plain, text) = try makeView(handler: false, tappable: false)
        XCTAssertNotEqual(try XCTUnwrap((plain.accessibilityChildren() as? [LoomAccessibilityElement])?.first).accessibilityRole(), .group)
    }

    func testAnActionTapDoesNotAlsoTapItsContainer() throws {
        let (view, element) = try makeView()
        click(view, try point(view, element, action: 0))
        XCTAssertEqual(view.runtime.value(of: "action"), .string("mention"))
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(0))
        let frame = view.rect(of: element)
        click(view, CGPoint(x: frame.minX + 3, y: frame.midY))
        XCTAssertEqual(view.runtime.value(of: "taps"), .int(1))
    }

    func testADragThatStartsOnAnActionSelectsInsteadOfTapping() throws {
        let (view, element) = try makeView(textModifiers: ".selectable()")
        let start = try point(view, element, action: 0)
        let frame = view.rect(of: element)
        let end = CGPoint(x: frame.minX + 200, y: start.y)
        view.mouseDown(with: event(view, .leftMouseDown, start))
        view.mouseDragged(with: event(view, .leftMouseDragged, CGPoint(x: start.x + 40, y: start.y)))
        view.mouseDragged(with: event(view, .leftMouseDragged, end))
        view.mouseUp(with: event(view, .leftMouseUp, end))
        XCTAssertNotNil(view.selectedPageText)
        XCTAssertEqual(view.runtime.value(of: "count"), .int(0))
    }

    func testReturningToTheStartOfATextDragClearsSelectionWithoutTriggeringTheAction() throws {
        let (view, element) = try makeView(textModifiers: ".selectable()")
        let start = try point(view, element, action: 0)
        let end = CGPoint(x: view.rect(of: element).minX + 200, y: start.y)
        view.mouseDown(with: event(view, .leftMouseDown, start))
        for _ in 0..<2 {
            view.mouseDragged(with: event(view, .leftMouseDragged, end))
            XCTAssertNotNil(view.selectedPageText)
            view.mouseDragged(with: event(view, .leftMouseDragged, start))
            XCTAssertNil(view.selectedPageText)
        }
        view.mouseUp(with: event(view, .leftMouseUp, start))
        XCTAssertNil(view.selectedPageText)
        XCTAssertEqual(view.runtime.value(of: "count"), .int(0))
    }

    func testTheHostQueryAndCursorWorkUnderHostPointerClosures() throws {
        let (view, element) = try makeView()
        view.pointerCursor = { _ in .iBeam }
        let box = view.text.box(element, maxWidth: element.frame.width), origin = element.frame.origin
        view.allowsHitTest = { [weak view] p in view?.session.handle?.observe([.string("inlineAction"), .double(p.x), .double(p.y)]) != nil }
        let p = try point(view, element, action: 1)
        var hit = try XCTUnwrap(view.session.handle?.observe([.string("inlineAction"), .double(p.x), .double(p.y)]))
        let action = box.actions[try XCTUnwrap(hit.count())]
        XCTAssertEqual(action.id, "copy")
        XCTAssertEqual(action.payload, .string("code"))
        XCTAssertTrue(LoomHostCursor.named(action.cursor) === NSCursor.crosshair)
        let frame = view.rect(of: element)
        XCTAssertEqual(try XCTUnwrap(hit.rect()).offsetBy(dx: origin.x, dy: origin.y), hotspot.offsetBy(dx: frame.minX, dy: frame.minY))
        XCTAssertTrue(view.hitTest(view.convert(p, to: view.superview)) === view)
        XCTAssertNil(view.hitTest(view.convert(CGPoint(x: frame.minX + 3, y: frame.midY), to: view.superview)))
        view.mouseMoved(with: event(view, .mouseMoved, p))
        XCTAssertTrue(NSCursor.current === NSCursor.crosshair)
        XCTAssertEqual(view.runtime.value(of: "lastPhase"), .string("enter"))
    }
}
