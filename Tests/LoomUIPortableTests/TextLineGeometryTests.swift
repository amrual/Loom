#if canImport(CoreText)
import CoreText
#endif
import Foundation
@testable import LoomCore
@testable import LoomUI
import XCTest

final class TextLineGeometryTests: XCTestCase {
    private let shaper = FixedShaper()

    #if canImport(AppKit) && canImport(CoreText)
    private let font = LoomFont.systemFont(ofSize: 13)
    private func breaker(_ text: String) -> LoomTypesetter.Breaker {
        LoomTypesetter.Breaker(NSAttributedString(string: text, attributes: [.font: font]))
    }
    #else
    private let font = LoomFont(name: "Fixed", size: 13, ascender: 12, descender: -3, capHeight: 9)
    private func breaker(_ text: String) -> LoomClusterBreaker { content(text).breaker() }
    #endif

    private func content(_ text: String) -> LoomClusterText {
        LoomClusterText([.init(text, style: LoomClusterStyle(font: font))], shaper: shaper)
    }

    private func geometry(_ text: String, breaks: [Int]) -> TextLineGeometry<LoomClusterLine> {
        let breaker = content(text).breaker()
        var start = 0
        let lines = breaks.map { count in
            defer { start += count }
            return breaker.line(at: start, count: count)
        }
        return TextLineGeometry(lines: lines, origins: lines.indices.map { CGPoint(x: 0, y: 15 + CGFloat($0) * 20) }, lineHeight: 15, string: text as NSString)
    }

    func testDraggingAcrossLinesSelectsBetweenThePoints() throws {
        let geometry = geometry("abcdefg", breaks: [4, 3]), page = try pageForSelection()
        let range = try XCTUnwrap(geometry.selectedRange(start: CGPoint(x: 11, y: 15), current: CGPoint(x: 21, y: 35), page: page))
        XCTAssertEqual(range, NSRange(location: 1, length: 5))
        XCTAssertEqual(geometry.selectedRange(start: CGPoint(x: 21, y: 35), current: CGPoint(x: 11, y: 15), page: page), range)
        XCTAssertEqual(geometry.selectedRange(start: CGPoint(x: 11, y: 15), current: CGPoint(x: 21, y: 35), byWord: true, page: page), NSRange(location: 0, length: 7))
        let rects = geometry.selectionRects(range)
        XCTAssertEqual(rects.map(\.minX), [10, 0])
        XCTAssertEqual(rects.map(\.width), [30, 20])
        XCTAssertEqual(geometry.selectionRects(range, paintX: { CGFloat($0) + 3 + $1.x }).map(\.minX), [13, 4])
        XCTAssertEqual(geometry.selectionRects(range, maxY: 10).count, 1)
    }

    func testDraggingByWordSelectsTheWordsUnderBothPoints() throws {
        let page = try pageForSelection()
        func drag(_ start: CGFloat, _ current: CGFloat, in text: String = "one two three", breaks: [Int]? = nil) -> NSRange? {
            geometry(text, breaks: breaks ?? [text.utf16.count]).selectedRange(start: CGPoint(x: start, y: 15), current: CGPoint(x: current, y: 15), byWord: true, page: page)
        }
        XCTAssertEqual(drag(28, 62), NSRange(location: 0, length: 7))
        XCTAssertEqual(drag(1, 68), NSRange(location: 0, length: 7))
        XCTAssertEqual(drag(42, 1), NSRange(location: 0, length: 7))
        XCTAssertEqual(drag(28, 32), NSRange(location: 0, length: 4))
        XCTAssertEqual(drag(45, 200, breaks: [8, 5]), NSRange(location: 4, length: 4))
        XCTAssertEqual(drag(5, 57, in: "ab \u{5e9}\u{5dc}\u{5d5}"), NSRange(location: 0, length: 6))
        XCTAssertEqual(drag(35, 5, in: "\u{5d0}\u{5d1} ab"), NSRange(location: 0, length: 5))
    }

    func testHitTestingFindsTheCharacterUnderThePoint() {
        let geometry = geometry("abcdefg", breaks: [4, 3])
        XCTAssertEqual(geometry.character(at: CGPoint(x: 18, y: 15)), 2)
        XCTAssertEqual(geometry.character(at: CGPoint(x: 18, y: 15), underPoint: true), 1)
        XCTAssertEqual(geometry.character(at: CGPoint(x: 29, y: 35)), 6)
        XCTAssertEqual(geometry.character(at: CGPoint(x: 29, y: 35), allowsEnd: true), 7)
        XCTAssertEqual(geometry.character(at: CGPoint(x: 90, y: 15)), -1)
        XCTAssertEqual(geometry.character(at: CGPoint(x: -4, y: 15), constrainsLeadingEdge: { _ in true }), -1)
        XCTAssertTrue(geometry.isOutsideText(CGPoint(x: 31, y: 35), line: 1))
        XCTAssertFalse(geometry.isOutsideText(CGPoint(x: 29, y: 35), line: 1))
        XCTAssertEqual(TextLineGeometry<LoomClusterLine>(lines: [], origins: [], lineHeight: 15, string: "").character(at: .zero), -1)
    }

    func testMixedDirectionsSplitASelection() {
        let line = content("ab\u{05D0}\u{05D1}\u{05D2}").breaker().line(at: 0, count: 5)
        XCTAssertTrue(line.mixesDirections)
        XCTAssertEqual(line.directionRuns, [
            LoomLineRun(range: NSRange(location: 0, length: 2), extent: LoomLineExtent(minX: 0, maxX: 20), isRightToLeft: false),
            LoomLineRun(range: NSRange(location: 2, length: 3), extent: LoomLineExtent(minX: 20, maxX: 50), isRightToLeft: true)
        ])
        XCTAssertEqual(line.visualSpans(NSRange(location: 1, length: 2)), [10 ... 20, 40 ... 50])
        XCTAssertEqual(line.visualSpans(NSRange(location: 0, length: 5)), [0 ... 50])
        let split = [LoomLineRun(range: NSRange(location: 0, length: 1), extent: LoomLineExtent(minX: 0, maxX: 9), isRightToLeft: false),
                     LoomLineRun(range: NSRange(location: 1, length: 4), extent: LoomLineExtent(minX: 11, maxX: 50), isRightToLeft: false)]
        XCTAssertEqual(line.runSpans(NSRange(location: 1, length: 4), in: split), [11 ... 50])
        XCTAssertFalse(content("abc").breaker().line(at: 0, count: 3).mixesDirections)
    }

    func testRevealMeasuresTheLineAndUsesTheAbsoluteEndOfTheShownRange() {
        let line = content("ab\ncdef").breaker().line(at: 3, count: 4)
        let origin = CGPoint(x: 8, y: 24)
        let info = line.revealLine(origin: origin)
        XCTAssertEqual(info.range, NSRange(location: 3, length: 4))
        XCTAssertEqual(info.origin, origin)
        XCTAssertEqual(info.descent, -font.descender)
        XCTAssertEqual(info.leading, font.leading)
        XCTAssertEqual(line.revealWidth(shown: NSRange(location: 3, length: 2), skipsTokens: false), .advance(20))
    }

    func testRevealUsesVisualSpansForRightToLeftAndMixedLines() {
        let rtl = content("\u{05D0}\u{05D1}\u{05D2}").breaker().rest(at: 0)
        XCTAssertEqual(rtl.revealWidth(shown: NSRange(location: 0, length: 1), skipsTokens: false), .spans([20 ... 30]))
        let mixed = content("ab\u{05D0}\u{05D1}\u{05D2}").breaker().rest(at: 0)
        XCTAssertEqual(mixed.revealWidth(shown: NSRange(location: 0, length: 3), skipsTokens: false), .spans([0 ... 20, 40 ... 50]))
    }

    func testRightToLeftRevealCanExcludeTheTruncationToken() {
        let content = content("\u{05D0}\u{05D1}\u{05D2}\u{05D3}")
        let line = content.breaker().rest(at: 0).cut(to: 30, truncation: .end, mark: content.mark("\u{2026}", font: font, color: LoomColor.fallbackInk))
        let shown = NSRange(location: 0, length: 2)
        XCTAssertEqual(line.revealWidth(shown: shown, skipsTokens: true), .spans([10 ... 30]))
        XCTAssertEqual(line.revealWidth(shown: shown, skipsTokens: false), .spans([0 ... 30]))
    }

    func testAnEllipsisIsLeftOutOfTheSpans() {
        let content = content("abcdefg")
        let line = content.breaker().line(at: 0, count: 7).cut(to: 30, truncation: .end, mark: content.mark("\u{2026}", font: font, color: LoomColor.fallbackInk))
        XCTAssertEqual(line.runSpans(NSRange(location: 0, length: 7), skipsTokens: true), [0 ... 20])
        XCTAssertEqual(line.directionRuns.filter(\.isToken).count, 1)
    }

    func testWordsAndParagraphsAroundACharacter() {
        XCTAssertEqual(LoomShownTextSelection.word(in: "hello big world", atUTF16: 7), NSRange(location: 6, length: 3))
        XCTAssertEqual(LoomShownTextSelection.word(in: "hello", atUTF16: 4), NSRange(location: 0, length: 5))
        XCTAssertEqual(LoomShownTextSelection.paragraph(in: "one\ntwo\nthree", atUTF16: 5), NSRange(location: 4, length: 3))
        XCTAssertEqual(LoomShownTextSelection.paragraph(in: "one\ntwo\nthree", atUTF16: 9), NSRange(location: 8, length: 5))
    }

    private func quoted(_ text: String, _ range: NSRange, header: String? = nil, width: CGFloat, limit: Int = .max) -> (lines: [LoomShapedLine], origins: [CGPoint], width: CGFloat, height: CGFloat, truncated: Bool, boxes: [TextQuote], source: LoomShapedLine?) {
        var quote = LoomQuote(id: "q", color: .token("accent"))
        quote.header = header
        return TextSystem.quotedLines(breaker(text), width: width, limit: limit, quotes: [(range, quote)], lineHeight: 15, spacing: 1, truncation: 0,
                                      attrs: LoomCoreTextBackend.Style(font: font), font: FontSpec(), theme: .light)
    }

    func testAQuoteHeaderAddsItsSpaceAndLinesOfAQuoteShareABox() {
        let text = "one two three four", whole = NSRange(location: 0, length: text.utf16.count)
        let bare = quoted(text, whole, width: 100), headed = quoted(text, whole, header: "Name", width: 100)
        XCTAssertGreaterThan(bare.lines.count, 1)
        XCTAssertEqual(bare.boxes.count, 1)
        XCTAssertTrue(bare.origins.allSatisfy { $0.x == 8 })
        XCTAssertEqual(headed.height, bare.height + TextQuoteMetrics.headerSpace)
        XCTAssertEqual(headed.lines.count, bare.lines.count)
        XCTAssertFalse(bare.truncated)
    }

    func testTheLastAllowedLineIsFittedBesideTheQuotesInset() {
        let long = "one two three four five six seven eight nine ten", length = long.utf16.count
        func width(_ text: String, _ range: NSRange, limit: Int) -> CGFloat {
            let layout = quoted(text, range, width: 200, limit: limit)
            XCTAssertEqual(layout.lines.count, limit)
            XCTAssertTrue(layout.truncated)
            return layout.lines.last?.flowWidth ?? 0
        }
        XCTAssertTrue((150...172).contains(width("\(long)\n\(long)", NSRange(location: 0, length: length), limit: 1)))
        XCTAssertTrue((173...200).contains(width("\(long)\n\(long)", NSRange(location: length + 1, length: length), limit: 1)))
        XCTAssertTrue((173...200).contains(width("one\n\(long)", NSRange(location: 0, length: 3), limit: 2)))
        XCTAssertTrue((150...172).contains(width("one\n\(long)", NSRange(location: 4, length: length), limit: 2)))
    }

    func testTheIconOfAQuoteSitsInItsCornerOrInItsHeader() {
        let box = CGRect(x: 10, y: 20, width: 100, height: 60), size = CGSize(width: 12, height: 8)
        XCTAssertEqual(TextQuoteMetrics.icon(size, in: box, hasHeader: false), CGRect(x: 94, y: 24, width: 12, height: 8))
        XCTAssertEqual(TextQuoteMetrics.icon(size, in: box, hasHeader: true), CGRect(x: 95, y: 27, width: 12, height: 8))
    }

    func testPackedGlyphsStayInsideAndApart() {
        let sizes = (0 ..< 60).map { (w: 5 + $0 * 7 % 23, h: 6 + $0 * 5 % 17) }
        let packing = GlyphPacking(count: sizes.count, limit: 4096) { sizes[$0] }
        let rects = sizes.indices.map { CGRect(x: packing.cells[$0].x, y: packing.cells[$0].y, width: sizes[$0].w, height: sizes[$0].h) }
        for (i, rect) in rects.enumerated() {
            XCTAssertLessThanOrEqual(rect.maxX, CGFloat(packing.width))
            XCTAssertLessThanOrEqual(rect.maxY, CGFloat(packing.height))
            XCTAssertFalse(rects.dropFirst(i + 1).contains { $0.insetBy(dx: -0.5, dy: -0.5).intersects(rect) })
        }
        let empty = GlyphPacking(count: 0, limit: 4096) { _ in (0, 0) }
        XCTAssertEqual([empty.width, empty.height], [0, 0])
    }
}
