import XCTest
import LoomApp; @testable import LoomCore

final class MarkdownLabelTests: XCTestCase {
    func testAdjacentLinksKeepDistinctTargetSpellings() {
        let first = "https://example.test/caf\u{e9}"
        let second = "https://example.test/cafe\u{301}"
        let source = "[🌐](\(first))[B](\(second))[!](\(second))"
        let spans: Value = .list([.record(["text": "🌐", "link": .string(first)]),
                                  .record(["text": "B", "link": .string(second)]),
                                  .record(["text": "!", "link": .string(second)])])
        let marked = LoomSpans.parse(.list([.string(source)]), markdown: LoomMarkdown.linksOnly, boldInk: nil)
        for links in [LoomMarkdown.parse(source).links, LoomRichMarkdown.parse(source).links, LoomSpans.parse(spans).links, marked.links] {
            XCTAssertEqual(links.map(\.range), [NSRange(location: 0, length: 2), NSRange(location: 2, length: 2)])
            XCTAssertEqual(links.map { Array($0.target.utf8) }, [Array(first.utf8), Array(second.utf8)])
        }
    }

    func testANewMarkdownModeDropsTheEarlierBoldColour() {
        let coloured = Value.record(["weight": .string("bold"), "color": .string("#ff0000")])
        for plain in [Value.bool(true), .string("medium")] {
            var style = Style()
            style.apply(.markdown, coloured)
            XCTAssertNotNil(style.markdownInk)
            style.apply(.markdown, plain)
            XCTAssertNil(style.markdownInk)
        }
    }
}
