import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class SpanSelectionTests: XCTestCase {
    private let runs: Value = .list([
        .record(["text": .string("🐈 Read "), "weight": .string("bold")]),
        .record(["text": .string("more about wrapped links"), "link": .string("article")])
    ])

    func testRunEdgesMatchCoreTextCaretOffsets() throws {
        let texts = ["Hello search world AVATo fi ffi", "Привет мир поиск ёй", "a👨‍👩‍👧b c", "e\u{301}cole vita", "日本語 text 中文", "tab\there x", "नमस्ते दुनिया", "שלום world", "x  y  "]
        var edges = 0
        for text in texts {
            let length = (text as NSString).length
            for start in 0..<length {
                for end in (start + 1)...length {
                    let parts = [NSRange(location: 0, length: start), NSRange(location: start, length: end - start), NSRange(location: end, length: length - end)]
                    for kern in [nil, 0.4] as [Double?] {
                        let rich = NSMutableAttributedString(string: text, attributes: [.font: NSFont.systemFont(ofSize: 14)])
                        rich.addAttribute(.backgroundColor, value: NSColor.red, range: parts[1])
                        if let kern { rich.addAttribute(.kern, value: kern, range: parts[start % 2]) }
                        let line = CTLineCreateWithAttributedString(rich)
                        let box = TextBox(key: TextKey(text: text, font: FontSpec(), lineLimit: 0, align: .start, strike: false, underline: false), width: 1000, lines: [line], origins: [.zero], size: .zero)
                        box.string = text as NSString
                        for index in [start, end] {
                            guard let edge = box.runEdge(at: index, in: line) else { continue }
                            edges += 1
                            XCTAssertEqual(edge, line.caret(at: index).primary, accuracy: 0.0001, "\(text) \(start) \(end) \(index)")
                        }
                    }
                }
            }
        }
        XCTAssertGreaterThan(edges, 1000)
    }

    func testSelectionPreservesAndRebasesPartialRuns() throws {
        let rich = LoomSpans.parse(runs)
        let selected = try XCTUnwrap(rich.slice(NSRange(location: 3, length: 9)))
        XCTAssertEqual(selected.string, "Read more")
        XCTAssertEqual(selected.runs.map(\.range), [NSRange(location: 0, length: 5), NSRange(location: 5, length: 4)])
        XCTAssertEqual(selected.runs.first?.weight, "bold")
        XCTAssertEqual(selected.links.first?.target, "article")
        XCTAssertEqual(rich.slice(NSRange(location: 0, length: 2))?.string, "🐈")
        XCTAssertNil(rich.slice(NSRange(location: 0, length: 1)))
        XCTAssertNil(rich.slice(NSRange(location: 1, length: 1)))
        XCTAssertNil(rich.slice(NSRange(location: NSNotFound, length: 1)))
        XCTAssertNil(rich.slice(NSRange(location: 1, length: Int.max)))
    }

    func testQuoteHeaderAndWrappedLinkInHostedSelection() throws {
        var rich = LoomSpans.parse(runs)
        var quote = LoomQuote(id: "1", color: .token("accent"))
        quote.header = "Reference"
        quote.link = "header"
        for i in rich.runs.indices { rich.runs[i].quote = quote }
        let registry = LoomHostText()
        let layout = try XCTUnwrap(TextSystem.shapeSpans(LoomParsedSpans(rich), font: FontSpec(size: 13), theme: .light, maxWidth: 122))
        let spans = LoomHostText.spans(id: "quote", generation: registry.register("quote", layout.withFixedColors()), text: rich.string)
        let document = try LoomCompiler.compile("""
        state body = []
        Text(spans: body).font(size: 13).selectable().id("body")
        """)
        var menu: LoomTextMenu?
        var context = LoomUIContext(theme: .light, localize: { $0 })
        context.platform.textMenu = { _, request in menu = request }
        let view = openPage(document: document, context: context, initialState: ["body": spans], frame: CGRect(origin: .zero, size: layout.size), trust: .app, hostTextRegistry: registry)
        let element = try XCTUnwrap(view.element(id: "body"))
        let box = view.text.box(element, maxWidth: element.frame.width)
        XCTAssertEqual(box.quotes.count, 1)
        let header = try XCTUnwrap(box.quotes.first?.headerFrame)
        let origin = element.frame.origin
        let headerPoint = CGPoint(x: header.midX + origin.x, y: header.midY + origin.y)
        XCTAssertEqual(view.link(at: headerPoint)?.target, "header")
        XCTAssertEqual(view.link(at: headerPoint)?.frame, header.offsetBy(dx: origin.x, dy: origin.y))
        XCTAssertTrue(view.opensMenu(event(view, .rightMouseDown, headerPoint)))
        XCTAssertEqual(menu?.link, "header")
        XCTAssertEqual(menu?.linkText, "Reference")
        XCTAssertEqual(menu?.text, "Reference")
        XCTAssertNil(menu?.selectionRange)
        XCTAssertNil(view.selectedPageText)
        let fragments = box.rects(for: box.links.map(\.range))
        XCTAssertGreaterThan(fragments.count, 1)
        for fragment in fragments where fragment.width > 0 {
            let point = CGPoint(x: fragment.midX + origin.x, y: fragment.midY + origin.y)
            let hit = try XCTUnwrap(view.link(at: point))
            XCTAssertEqual(hit.target, "article")
            XCTAssertTrue(hit.frame.contains(point))
        }
        let range = NSRange(location: 3, length: 9)
        let pieces = box.rects(for: [range])
        let first = try XCTUnwrap(pieces.first), last = try XCTUnwrap(pieces.last)
        let start = CGPoint(x: origin.x + first.minX + 1, y: origin.y + first.midY)
        let end = CGPoint(x: origin.x + last.maxX - 1, y: origin.y + last.midY)
        view.mouseDown(with: event(view, .leftMouseDown, start))
        view.mouseDragged(with: event(view, .leftMouseDragged, end))
        view.mouseUp(with: event(view, .leftMouseUp, end))
        let selected = try XCTUnwrap(view.selectedPageText)
        XCTAssertEqual(selected.range, range)
        XCTAssertEqual(selected.text, "Read more")
        XCTAssertEqual(box.selectedSpans(selected.range), rich.slice(range))
        XCTAssertEqual(box.selectedSpans(selected.range)?.quotes.first?.range, NSRange(location: 0, length: 9))
        view.clearTextSelection(inID: "body")
        XCTAssertNil(view.selectedPageText)
    }

    func testDoubleClickDragKeepsTheDraggedWordsOnMouseUp() throws {
        let view = try rendered(#"Text("alpha bravo gamma").font(size: 14).selectable().id("body")"#, width: 300, height: 40)
        let element = try XCTUnwrap(view.element(id: "body"))
        let box = view.text.box(element, maxWidth: element.frame.width)
        func mouse(_ type: NSEvent.EventType, at index: Int) -> NSEvent {
            let x = element.frame.minX + box.origins[0].x + CTLineGetOffsetForStringIndex(box.lines[0], index, nil) + 1
            return event(view, type, CGPoint(x: x, y: element.frame.midY), clicks: 2)
        }
        view.mouseDown(with: mouse(.leftMouseDown, at: 1))
        view.mouseDragged(with: mouse(.leftMouseDragged, at: 14))
        XCTAssertEqual(view.selectedPageText?.text, "alpha bravo gamma")
        view.mouseUp(with: mouse(.leftMouseUp, at: 14))
        XCTAssertEqual(view.selectedPageText?.text, "alpha bravo gamma")
    }

    func testDoubleClickSelectsAWholeEmoji() throws {
        for (text, emoji) in [("I ❤️ it", "❤️"), ("a 👨‍👩‍👧 b", "👨‍👩‍👧"), ("ok ☺️", "☺️")] {
            let view = try rendered("Text(\"\(text)\").font(size: 14).selectable().id(\"body\")", width: 300, height: 40)
            let element = try XCTUnwrap(view.element(id: "body"))
            let box = view.text.box(element, maxWidth: element.frame.width)
            let span = try XCTUnwrap(box.visualSpans(box.string.range(of: emoji), in: box.lines[0]).first)
            let point = CGPoint(x: element.frame.minX + box.origins[0].x + (span.lowerBound + span.upperBound) / 2, y: element.frame.midY)
            view.mouseDown(with: event(view, .leftMouseDown, point, clicks: 2))
            view.mouseUp(with: event(view, .leftMouseUp, point, clicks: 2))
            XCTAssertEqual(view.selectedPageText.map { Array($0.text.unicodeScalars) }, Array(emoji.unicodeScalars), text)
        }
    }
}
