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
        let view = LoomView(document: document, initialState: ["body": spans], frame: CGRect(origin: .zero, size: layout.size), trust: .app, hostTextRegistry: registry)
        view.updateNow()
        let element = try XCTUnwrap(view.element(id: "body"))
        let box = try XCTUnwrap(view.textBox(element))
        XCTAssertEqual(box.quotes.count, 1)
        let header = try XCTUnwrap(box.quotes.first?.headerFrame)
        let origin = view.rect(of: element).origin
        let headerPoint = CGPoint(x: header.midX + origin.x, y: header.midY + origin.y)
        XCTAssertEqual(view.textLink(at: headerPoint)?.target, "header")
        XCTAssertEqual(view.textLink(at: headerPoint)?.frame, header.offsetBy(dx: origin.x, dy: origin.y))
        view.nativeParagraphText = LoomCoreTextBackend.Label(rich.string, font: .systemFont(ofSize: 13))
        XCTAssertEqual(view.nativeParagraphLink(at: headerPoint)?.target, "header")
        let event = try XCTUnwrap(NSEvent.mouseEvent(with: .rightMouseDown, location: headerPoint, modifierFlags: [], timestamp: 0,
                                                     windowNumber: 0, context: nil, eventNumber: 1, clickCount: 1, pressure: 1))
        var menu: LoomTextMenu?
        view.textMenu = { _, request in menu = request }
        XCTAssertTrue(view.openContextMenu(event, at: headerPoint))
        XCTAssertEqual(menu?.link, "header")
        XCTAssertEqual(menu?.linkText, "Reference")
        XCTAssertEqual(menu?.text, "Reference")
        XCTAssertNil(menu?.selectionRange)
        XCTAssertNil(view.selectedText)
        let fragments = box.rects(for: box.links.map(\.range))
        XCTAssertGreaterThan(fragments.count, 1)
        for fragment in fragments where fragment.width > 0 {
            let point = CGPoint(x: fragment.midX + origin.x, y: fragment.midY + origin.y)
            let hit = try XCTUnwrap(view.textLink(at: point))
            XCTAssertEqual(hit.target, "article")
            XCTAssertTrue(hit.frame.contains(point))
            XCTAssertEqual(view.nativeParagraphLink(at: point)?.frame, hit.frame)
        }
        let range = NSRange(location: 3, length: 9)
        view.setTextSelection(element, range)
        XCTAssertEqual(view.selectedSpans, rich.slice(range))
        XCTAssertEqual(view.selectedSpans?.quotes.first?.range, NSRange(location: 0, length: 9))
        view.permitsTextSelection = { false }
        XCTAssertNil(view.selectedSpans)
    }

    func testDoubleClickDragKeepsTheDraggedWordsOnMouseUp() throws {
        let view = try rendered("""
        Text("alpha bravo gamma").font(size: 14).selectable().id("body")
        """, width: 300, height: 40)
        let element = try XCTUnwrap(view.element(id: "body"))
        let box = try XCTUnwrap(view.textBox(element))
        let frame = view.rect(of: element)
        func mouse(_ type: NSEvent.EventType, at index: Int) throws -> NSEvent {
            let x = frame.minX + box.origins[0].x + CTLineGetOffsetForStringIndex(box.lines[0], index, nil) + 1
            return try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(CGPoint(x: x, y: frame.midY), to: nil), modifierFlags: [], timestamp: 0,
                                                    windowNumber: 0, context: nil, eventNumber: 0, clickCount: 2, pressure: 1))
        }
        view.mouseDown(with: try mouse(.leftMouseDown, at: 1))
        view.mouseDragged(with: try mouse(.leftMouseDragged, at: 14))
        XCTAssertEqual(view.selectedText, "alpha bravo gamma")
        view.mouseUp(with: try mouse(.leftMouseUp, at: 14))
        XCTAssertEqual(view.selectedText, "alpha bravo gamma")
    }

    func testDoubleClickSelectsAWholeEmoji() throws {
        for (text, emoji) in [("I ❤️ it", "❤️"), ("a 👨‍👩‍👧 b", "👨‍👩‍👧"), ("ok ☺️", "☺️")] {
            let view = try rendered("Text(\"\(text)\").font(size: 14).selectable().id(\"body\")", width: 300, height: 40)
            let element = try XCTUnwrap(view.element(id: "body"))
            let box = try XCTUnwrap(view.textBox(element))
            let frame = view.rect(of: element)
            let span = try XCTUnwrap(box.visualSpans(box.string.range(of: emoji), in: box.lines[0]).first)
            let point = CGPoint(x: frame.minX + box.origins[0].x + (span.lowerBound + span.upperBound) / 2, y: frame.midY)
            for type in [NSEvent.EventType.leftMouseDown, .leftMouseUp] {
                let event = try XCTUnwrap(NSEvent.mouseEvent(with: type, location: view.convert(point, to: nil), modifierFlags: [], timestamp: 0,
                                                             windowNumber: 0, context: nil, eventNumber: 0, clickCount: 2, pressure: 1))
                if type == .leftMouseDown { view.mouseDown(with: event) } else { view.mouseUp(with: event) }
            }
            XCTAssertEqual(view.selectedText.map { Array($0.unicodeScalars) }, Array(emoji.unicodeScalars), text)
        }
    }
}
