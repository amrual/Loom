import AppKit
@testable import LoomCompiler
@testable import LoomCore
@_spi(LoomTools) @testable import LoomUI
import XCTest
import LoomCoreAnimationCA

private final class SearchInput: EmptyControl {
    var text = "", writes: [String] = []
    let changed: (Value) -> Void
    init(_ changed: @escaping (Value) -> Void) { self.changed = changed }
    override func update(_ element: LoomMediaSlot, theme: LoomTheme, animated: Bool) { if text != element.text { text = element.text; writes.append(text) } }
    func type(_ letter: String) { text += letter; changed(.string(text)) }
}

final class PageFieldChangeTests: LoomUITestCase {
    func testAFieldInAScrollViewTakesEveryLetter() throws {
        for (projected, quick) in [(true, false), (true, true), (false, false), (false, true)] {
            try autoreleasepool {
                let step = "projected \(projected), quick \(quick)"
                let view = try shown(openPage(Self.fixture("rust-page-scrolled-fields"), width: 240, height: 200, trust: .app))
                let window = try XCTUnwrap(view.window)
                if projected { XCTAssertNotNil(view.readElements(), step) }
                func type(_ text: String) throws {
                    for letter in text {
                        let editor = try XCTUnwrap(window.firstResponder as? LoomMacPageView, step)
                        editor.insertText(String(letter), replacementRange: editor.selectedRange())
                        if quick { RunLoop.main.run(mode: .default, before: .distantPast) } else { settle() }
                    }
                    settle()
                }
                XCTAssertTrue(view.focusField(id: "name"))
                let field = try XCTUnwrap(view.textInputResponder(id: "name"))
                try type("abcd")
                XCTAssertEqual(view.value(of: "name"), .string("abcd"), step)
                XCTAssertEqual(view.focusedFieldId, "name", step)
                XCTAssertTrue(view.textInputResponder(id: "name") === field, step)
                XCTAssertTrue(view.focusField(id: "about")); try type("ef")
                XCTAssertEqual(view.value(of: "about"), .string("ef"), step); XCTAssertTrue(view.focusField(id: "name"))
                view.doCommand(by: #selector(NSResponder.deleteBackward(_:)))
                settle()
                XCTAssertEqual(view.value(of: "name"), .string("abc"), step)
            }
        }
    }

    private func pageWithSearch(_ look: String) throws -> (view: LoomMacPageView, input: () -> SearchInput?, scroll: (String) -> Void) {
        weak var input: SearchInput?
        let context = LoomUIContext(theme: .light, localize: { $0 }, nativeControls: [.textField], makeNativeControl: { _, changed in
            let made = SearchInput(changed)
            input = made
            return made
        })
        let view = try shown(openPage(document: LoomCompiler.compile(Self.fixture("rust-page-search-scroll").replacingOccurrences(of: ".lineLimit(1)", with: look + #".rich(["plainGrowing": true])"#)), context: context, frame: CGRect(x: 0, y: 0, width: 200, height: 160), trust: .app))
        return (view, { input }, { view.handle($0); view.updateNow(); settle() })
    }

    func testLettersStayInAFieldWhenThePageScrolls() throws {
        for look in [".lineLimit(1)", ".lineLimit(3)", ".secure(true)"] {
            let (view, input, scroll) = try pageWithSearch(look)
            for text in ["a", "ab", "abc"] {
                try XCTUnwrap(input()).type(String(XCTUnwrap(text.last))); view.updateNow(); settle()
                scroll("find")
                XCTAssertEqual(input()?.text, text, look); XCTAssertEqual(view.value(of: "query"), .string(text), look)
            }
            XCTAssertEqual(input()?.writes, [], look)
        }
    }

    func testTextSetByThePageWinsOverLettersWhenThePageScrolls() throws {
        for (event, text) in [("clear", ""), ("pick", "picked"), ("move", "a"), ("replace", "other")] { for isDrawn in [true, false] {
            let step = "\(event), drawn \(isDrawn)"
            let (view, input, scroll) = try pageWithSearch(".lineLimit(1)")
            try XCTUnwrap(input()).type("a")
            if isDrawn { view.updateNow(); settle() }
            scroll(event)
            XCTAssertEqual(input()?.text, text, step)
            try XCTUnwrap(input()).type("b"); view.updateNow(); settle()
            scroll("find")
            XCTAssertEqual(input()?.text, text + "b", step)
        } }
    }

    func testSearchAndTokenSelectionAfterInsertion() throws {
        let fields = ["SearchField(\"Find\", text: $words)", "TokenField(\"Add\", text: $words, tokens: [[\"id\": 1, \"title\": \"Alice\"]])"]
        for (field, other) in fields.flatMap({ [($0, ""), ($0, "TextField(\"Other\", text: $other).frame(width: 200, height: 30)")] }) {
            for opensLater in [true, false] {
                let source = "state words = \"\"\nstate other = \"\"\nstate open = \(!opensLater)\nVStack(spacing: 0) { Rect().frame(width: 200, height: 40)\nif open { \(field).frame(width: 200, height: 40).id(\"late\") }\n\(other)\nSpacer() }"
                let view = try shown(openPage(source, width: 240, height: 160, trust: .app))
                let window = try XCTUnwrap(view.window)
                if opensLater {
                    view.set("open", .bool(true))
                    view.updateNow()
                }
                let place = CGPoint(x: 50, y: 60)
                XCTAssertTrue(view.hitTest(view.convert(place, to: view.superview)) === view)
                view.mouseDown(with: event(view, .leftMouseDown, place))
                view.mouseDragged(with: event(view, .leftMouseDragged, CGPoint(x: 52, y: 60)))
                view.mouseUp(with: event(view, .leftMouseUp, CGPoint(x: 52, y: 60)))
                for (letter, text) in [("a", "a"), ("b", "ab"), ("c", "abc")] {
                    view.insertText(letter, replacementRange: view.selectedRange())
                    view.updateNow()
                    XCTAssertTrue(window.firstResponder === view)
                    XCTAssertEqual(view.focusedFieldId, "late")
                    var input = view.editing?.body
                    XCTAssertEqual([input?.text(), view.value(of: "words")?.asString], [text, text])
                }
                let box = view.convert(window.convertFromScreen(view.firstRect(forCharacterRange: NSRange(location: 0, length: 0), actualRange: nil)), from: nil)
                let start = CGPoint(x: box.minX + 1, y: box.midY)
                let end = CGPoint(x: start.x + 99, y: box.midY)
                view.mouseDown(with: event(view, .leftMouseDown, start))
                view.mouseDragged(with: event(view, .leftMouseDragged, end))
                view.mouseUp(with: event(view, .leftMouseUp, end))
                XCTAssertEqual(view.selectedRange(), NSRange(location: 0, length: 3))
                view.insertText("d", replacementRange: view.selectedRange())
                view.updateNow()
                XCTAssertTrue(window.firstResponder === view)
                var input = view.editing?.body
                XCTAssertEqual([input?.text(), view.value(of: "words")?.asString], ["d", "d"])
            }
        }
    }

    private func visibleSearch(_ view: LoomMacPageView, _ step: String, line: UInt = #line) throws {
        let field = try XCTUnwrap(view.attachmentLayers(id: "search").first)
        let chain = Array(sequence(first: field, next: \.superlayer))
        XCTAssertTrue(view.isLive && chain.contains { $0 === view.layer }, step, line: line)
        XCTAssertTrue(chain.allSatisfy { $0.opacity > 0 && !$0.isHidden }, step, line: line)
        XCTAssertEqual(field.convert(field.bounds, to: view.content).minY, try XCTUnwrap(view.pageRect(id: "search")).minY, accuracy: 1, step, line: line)
    }

    func testFieldsStayInTheRustLayerWhileThePageIsLive() throws {
        let source = try Self.fixture("rust-page-fields")
        let view = try shown(openPage(document: LoomCompiler.compile(source), frame: CGRect(x: 0, y: 0, width: 300, height: 240), trust: .app, rendersInitially: false))
        let other = try shown(openPage(document: LoomCompiler.compile(source), frame: CGRect(x: 0, y: 0, width: 300, height: 240), trust: .app, rendersInitially: false))
        XCTAssertEqual(view.renderPasses, 1)
        XCTAssertEqual(view.runtime.stats.evaluations, 0)
        func update(_ step: String, line: UInt = #line) throws {
            for turn in 1 ... 2 { view.updateNow(); try visibleSearch(view, "\(step), update \(turn)", line: line) }
        }
        try visibleSearch(view, "opened")
        try update("no change")
        let list = try XCTUnwrap(view.element(id: "list"))
        for offset in [3.0, 17, 0] {
            view.scroll(list, toOffset: offset, animated: false)
            try visibleSearch(view, "scrolled to \(offset)")
            try update("scrolled to \(offset)")
        }
        view.set("count", .int(1)); try update("a value")
        view.replaceTheme(.dark); try visibleSearch(view, "dark"); try update("dark")
        other.updateNow(); try visibleSearch(other, "the other page")
        view.set("dashed", .bool(true)); try update("dashed")
        view.set("dashed", .bool(false)); try update("solid")
        view.replaceTheme(.light); try update("live again")
        try visibleSearch(other, "the other page")
    }

    func testMarkedQuerySurvivesBorderAndThemeChanges() throws {
        let view = try shown(openPage(Self.fixture("rust-page-fields"), width: 300, height: 240, trust: .app))
        let window = try XCTUnwrap(view.window)
        XCTAssertTrue(view.textInputResponder(id: "search") === view)
        XCTAssertTrue(view.focusField(id: "search"))
        let input = view, none = NSRange(location: NSNotFound, length: 0)
        input.insertText("abc", replacementRange: none)
        input.setMarkedText("ni", selectedRange: NSRange(location: 1, length: 1), replacementRange: none)
        func check(_ step: String, line: UInt = #line) {
            XCTAssertTrue(window.firstResponder === input, step, line: line)
            var body = input.editing?.body
            XCTAssertEqual(body?.text(), "abcni", step, line: line)
            XCTAssertEqual(input.markedRange(), NSRange(location: 3, length: 2), step, line: line)
            XCTAssertEqual(input.selectedRange(), NSRange(location: 4, length: 1), step, line: line)
        }
        check("typed")
        for _ in 0 ..< 2 { view.updateNow(); try visibleSearch(view, "typed"); check("updated") }
        view.set("dashed", .bool(true)); view.updateNow()
        try visibleSearch(view, "dashed"); check("dashed")
        view.set("dashed", .bool(false)); view.replaceTheme(.dark); view.updateNow()
        try visibleSearch(view, "live again"); check("live again")
    }

    func testAPresentedFieldIsSeenInItsHost() throws {
        let source = "state query = \"\"\nZStack(alignment: .topLeading) { ZStack(alignment: .topLeading) { SearchField(\"Search\", text: $query).id(\"search\").frame(width: 160, height: 32) }.frame(width: 200, height: 120).background(\"#ffffff\").margin(leading: 50, top: 40).id(\"container\") }.frame(width: 300, height: 240)"
        let view = try shown(openPage(source, width: 300, height: 240, trust: .app))
        let container = try XCTUnwrap(view.element(id: "container")), host = LoomPresentationHost(frame: container.frame)
        view.addSubview(host)
        view.present("container", in: host)
        let field = try XCTUnwrap(view.attachmentLayers(id: "search").first)
        for turn in 1 ... 3 {
            view.updateNow()
            XCTAssertTrue(view.isLive)
            let above = Array(sequence(first: field, next: \.superlayer))
            XCTAssertTrue(above.contains { $0 === host.layer }, "update \(turn)")
            XCTAssertTrue(above.allSatisfy { $0.opacity > 0 && !$0.isHidden }, "update \(turn)")
        }
    }

    #if DEBUG
    func testAFieldInAScrollAreaThatIsOpenFromTheStartTakesTheClick() throws {
        let source = "state name = \"\"\nstate bio = \"\"\nZStack { Text(\"page\")\nZStack { Rect().fill(\"#00000040\").fillWidth().fillHeight()\nScrollView { VStack(spacing: 8) { TextField(\"Name\", text: $name).id(\"f\").frame(height: 32)\nTextField(\"Bio\", text: $bio).id(\"g\").frame(height: 32) }.padding(20) }.frame(width: 340, height: 200).background(\"#ffffff\") }.fillWidth().fillHeight() }.fillWidth().fillHeight()"
        let view = try shown(openPage(source, width: 420, height: 500, trust: .app))
        let reference: [CGRect] = try swiftDrawing("field-frames")
        XCTAssertEqual(view.elements(where: { $0.kind == .textField }).count, 2)
        XCTAssertEqual(reference.count, 2)
        for (id, frame) in zip(["f", "g"], reference) {
            let outer = try XCTUnwrap(view.pageRect(id: id))
            XCTAssertEqual(outer, view.element(id: id)?.frame)
            let field = outer.insetBy(dx: view.textFieldInset, dy: view.textFieldInset)
            XCTAssertEqual(field.minX, frame.minX, accuracy: 1)
            XCTAssertEqual(field.minY, frame.minY, accuracy: 1)
            XCTAssertEqual(field.width, frame.width, accuracy: 1)
            XCTAssertEqual(field.height, frame.height, accuracy: 1)
            let center = CGPoint(x: field.midX, y: field.midY)
            XCTAssertTrue(view.hitTest(view.convert(center, to: view.superview)) === view)
            click(view, center)
            XCTAssertEqual(view.focusedFieldId, id)
        }
    }
    #endif
}
