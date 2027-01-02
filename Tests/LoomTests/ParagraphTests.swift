#if canImport(CoreText)
import CoreText
#endif
import Foundation
import XCTest
@testable import LoomCore

final class ParagraphTests: XCTestCase {
    #if canImport(CoreGraphics)
    private let ink = LoomColor(srgbRed: 1, green: 0, blue: 0, alpha: 1)
    #else
    private let ink = LoomColor.black
    #endif

    #if canImport(AppKit) && canImport(CoreText)
    private let font = LoomFont.loomMonospaced(ofSize: 10 / 0.62, weight: .regular)
    private let small = LoomFont.loomMonospaced(ofSize: 10 / 0.62, weight: .bold)
    #else
    private let font = LoomFont(name: "Fixed", size: 10 / 0.62, ascender: 12, descender: -3, capHeight: 9, isMonospaced: true)
    private let small = LoomFont(name: "Small", size: 10 / 0.62, ascender: 8, descender: -2, capHeight: 6, isMonospaced: true)
    #endif

    private func content(_ text: String, kern: CGFloat = 0) -> LoomClusterText {
        LoomClusterText([.init(text, style: LoomClusterStyle(font: font, kern: kern))])
    }

    private func block(_ location: Int, _ length: Int, id: Int = 0) -> LoomParagraphBlock {
        LoomParagraphBlock(range: NSRange(location: location, length: length), padding: 4, trailingInset: 20, id: id)
    }

    private func breaks(_ text: String, width: CGFloat) -> [String] {
        let content = content(text)
        let breaker = content.breaker()
        var result: [String] = []
        var start = 0
        while start < content.length {
            let count = breaker.suggestedCount(at: start, width: width)
            guard count > 0 else { break }
            result.append((text as NSString).substring(with: NSRange(location: start, length: count)))
            start += count
        }
        return result
    }

    func testLinesBreakAfterSpacesHyphensAndHardBreaks() {
        XCTAssertEqual(breaks("one two three", width: 75), ["one two ", "three"])
        XCTAssertEqual(breaks("one two", width: 70), ["one two"])
        XCTAssertEqual(breaks("well-known", width: 60), ["well-", "known"])
        XCTAssertEqual(breaks("a\n\nb", width: 100), ["a\n", "\n", "b"])
        XCTAssertEqual(breaks("a\u{A0}b c", width: 35), ["a\u{A0}b ", "c"])
    }

    func testFigureSpaceKeepsANumberOnOneLine() {
        XCTAssertEqual(breaks("a 1\u{2007}000", width: 55), ["a ", "1\u{2007}000"])
    }

    func testLongWordsAndIdeographsBreakBetweenClusters() {
        XCTAssertEqual(breaks("abcdef", width: 25), ["ab", "cd", "ef"])
        XCTAssertEqual(breaks("👨‍👩‍👧‍👦👨‍👩‍👧‍👦", width: 5), ["👨‍👩‍👧‍👦", "👨‍👩‍👧‍👦"])
        XCTAssertEqual(breaks("ab漢字", width: 40), ["ab漢", "字"])
        XCTAssertEqual(breaks("abc", width: 0), [])
    }

    func testIdeographsKeepTheirPunctuation() {
        XCTAssertEqual(breaks("漢字。漢字", width: 40), ["漢", "字。", "漢字"])
        XCTAssertEqual(breaks("漢字「漢」", width: 50), ["漢字", "「漢」"])
        XCTAssertEqual(breaks("漢字!漢", width: 40), ["漢", "字!", "漢"])
        XCTAssertEqual(breaks("漢字\u{A0}漢", width: 50), ["漢", "字\u{A0}漢"])
    }

    func testHyphensStayWithTheNumberTheyPrecede() {
        XCTAssertEqual(breaks("low -5", width: 55), ["low ", "-5"])
        XCTAssertEqual(breaks("on 2026-12-22", width: 105), ["on ", "2026-12-22"])
        XCTAssertEqual(breaks("over-long", width: 60), ["over-", "long"])
    }

    func testTrailingSpacesDoNotCountAsInk() {
        let line = content("ab  ").breaker().rest(at: 0)
        XCTAssertEqual(line.metrics.width, 40)
        XCTAssertEqual(line.metrics.inkWidth, 20)
        XCTAssertEqual(line.pen(flush: 1, width: 100), 80)
        XCTAssertEqual(line.pen(flush: 1, width: 10), 0)
    }

    func testCaretsAndHitsFollowRightToLeftRuns() {
        let line = content("ab שלו").breaker().rest(at: 0)
        XCTAssertFalse(line.startsRightToLeft)
        XCTAssertTrue(line.containsRightToLeft)
        XCTAssertEqual(line.glyphs.map(\.range.location), [0, 1, 2, 5, 4, 3])
        XCTAssertEqual(line.caret(at: 1).primary, 10)
        XCTAssertEqual(line.caret(at: 3), LoomLineCaret(primary: 60, secondary: 30))
        XCTAssertEqual(line.caret(at: 6).primary, 30)
        XCTAssertEqual(line.character(at: CGPoint(x: 2, y: 0)), 0)
        XCTAssertEqual(line.character(at: CGPoint(x: 8, y: 0)), 1)
        XCTAssertEqual(line.character(at: CGPoint(x: 58, y: 0)), 3)
        XCTAssertEqual(line.character(at: CGPoint(x: 32, y: 0)), 6)
        XCTAssertEqual(line.glyphExtent(of: NSRange(location: 3, length: 2)), LoomLineExtent(minX: 40, maxX: 60))
        XCTAssertNil(line.glyphExtent(of: NSRange(location: 9, length: 2)))
    }

    func testRightToLeftParagraphsKeepNumbersInOrder() {
        let line = content("שלו 12 אב").breaker().rest(at: 0)
        XCTAssertTrue(line.startsRightToLeft)
        XCTAssertEqual(line.glyphs.map(\.range.location), [8, 7, 6, 4, 5, 3, 2, 1, 0])
        let wrapped = content("שלו ab").breaker().line(at: 4, count: 2)
        XCTAssertEqual(wrapped.glyphs.map(\.range.location), [4, 5])
    }

    func testNumbersKeepRightToLeftWordsInReadingOrder() {
        func order(_ text: String) -> [Int] { content(text).breaker().rest(at: 0).glyphs.map(\.range.location) }
        XCTAssertEqual(order("12 שלו"), [5, 4, 3, 2, 0, 1])
        XCTAssertEqual(order("שלו 12 ab"), [7, 8, 6, 4, 5, 3, 2, 1, 0])
        XCTAssertEqual(order("שלו 1.5 25%"), [8, 9, 10, 7, 4, 5, 6, 3, 2, 1, 0])
        XCTAssertEqual(order("ab 12 cd"), Array(0..<8))
        XCTAssertEqual(order("ab, 12."), Array(0..<7))
    }

    func testRightToLeftLinesHangTheirTrailingSpaceOnTheLeft() {
        let breaker = content("שלו אב").breaker()
        let line = breaker.line(at: 0, count: 4)
        XCTAssertEqual(line.metrics.width, 40)
        XCTAssertEqual(line.metrics.inkWidth, 30)
        XCTAssertEqual(line.glyphs.map(\.x), [-10, 0, 10, 20])
        let pen = line.pen(flush: 1, width: 30)
        XCTAssertEqual(pen + line.caret(at: 0).primary, 30)
        XCTAssertEqual(line.glyphExtent(of: NSRange(location: 0, length: 3)), LoomLineExtent(minX: 0, maxX: 30))
    }

    func testTruncationKeepsTheAskedEnd() {
        let content = content("abcdefgh")
        let line = content.breaker().rest(at: 0)
        func shown(_ truncation: LoomTextTruncation, width: CGFloat) -> [Int] {
            let result = line.fitted(in: width, truncation: truncation, token: { content.mark("…", font: font, color: ink) }) { line.cut(to: width, truncation: truncation, mark: $0) } ?? line
            XCTAssertEqual(result.characterRange, NSRange(location: 0, length: 8))
            return result.glyphs.map { $0.isToken ? -1 : $0.range.location }
        }
        XCTAssertEqual(shown(.end, width: 81), [0, 1, 2, 3, 4, 5, 6, 7])
        XCTAssertEqual(shown(.end, width: 80), [0, 1, 2, 3, 4, 5, 6, 7])
        XCTAssertEqual(shown(.end, width: 79), [0, 1, 2, 3, 4, 5, -1])
        XCTAssertEqual(shown(.end, width: 30), [0, 1, -1])
        XCTAssertEqual(shown(.start, width: 50), [-1, 4, 5, 6, 7])
        XCTAssertEqual(shown(.middle, width: 50), [0, 1, -1, 6, 7])
        XCTAssertEqual(shown(.end, width: 1), [-1])
        let cut = line.cut(to: 50, truncation: .end, mark: content.mark("…", font: font, color: ink))
        XCTAssertEqual(cut.caret(at: 4).primary, 40)
        XCTAssertEqual(cut.caret(at: 6).primary, 0)
        XCTAssertEqual(cut.caret(at: 8).primary, 0)
    }

    func testALineIsAsWideAsItsGlyphs() throws {
        func check(_ line: LoomClusterLine, of string: String, _ note: String) {
            let fonts = line.glyphs.map(\.style.font), end = line.glyphs.last.map { $0.x + $0.advance } ?? 0
            let trailing = line.glyphs.sorted { $0.range.location < $1.range.location }.reversed()
                .prefix { !$0.isToken && (string as NSString).substring(with: $0.range).unicodeScalars.allSatisfy(\.properties.isWhitespace) }.reduce(0) { $0 + $1.advance }
            XCTAssertEqual(line.metrics, LoomLineMetrics(width: end - (line.glyphs.first?.x ?? 0), trailingWhitespace: trailing, ascent: fonts.map(\.ascender).max() ?? 0,
                                                         descent: fonts.map { -$0.descender }.max() ?? 0, leading: fonts.map(\.leading).max() ?? 0), note)
            XCTAssertEqual(line.containsRightToLeft, line.glyphs.contains(where: \.isRightToLeft), note)
        }
        let texts = ["", "plain words, 12 apples ", "\u{05D0}\u{05D1} \u{05D2}.  ", "\u{05D0}\u{05D1} plain words here", "\u{05D0} 12 \u{05D1}, 3.5 ", "abc \u{05D0}\u{05D1} 12 \u{05D2} xyz",
                     "\tone\ttwo \t ", "\u{05D0}\t\u{05D1} \t", "one\n\u{05D0}\u{05D1}\n12"]
        let styles = [LoomClusterStyle(font: small, kern: 0.1), LoomClusterStyle(font: font, kern: 1.0 / 3), LoomClusterStyle(font: small)]
        for text in texts {
            let content = LoomClusterText(styles.map { .init(text, style: $0) }), breaker = content.breaker()
            for width in [5, 35, 72, 1000] as [CGFloat] {
                var start = 0
                while start < content.length {
                    let count = breaker.count(at: start, width: width)
                    check(breaker.line(at: start, count: count), of: content.string, "\(text) \(start) \(width)")
                    for truncation in [.end, .middle, .start] as [LoomTextTruncation] {
                        let line = try breaker.lastLine(at: start, width: width, truncation: truncation, mark: self.content("\u{2026}").breaker().rest(at: 0))
                        check(line, of: content.string, "\(text) \(start) \(width) \(truncation)")
                    }
                    start += count
                }
            }
        }
    }

    func testRunsAreShapedWithTheirOwnText() {
        var struck = LoomClusterStyle(font: font), picture = LoomClusterStyle(font: font)
        let bold = LoomClusterStyle(font: small)
        struck.strikethrough = true
        picture.attachment = 20
        let text = LoomClusterText([.init("caf\u{E9} ", style: LoomClusterStyle(font: font)), .init("\u{1F468}\u{200D}\u{1F469}x", style: struck), .init("", style: bold),
                                    .init("\u{FFFC}", style: picture), .init("bold", style: bold), .init(" \u{43A}\u{43E}\u{442}", style: struck)])
        let breaker = text.breaker()
        let line = breaker.rest(at: 0)
        XCTAssertEqual(line.glyphs.map(\.range.location), [0, 1, 2, 3, 4, 5, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19])
        XCTAssertEqual(line.glyphs.map(\.advance), [10, 10, 10, 10, 10, font.pointSize, 10, 20, 10, 10, 10, 10, 10, 10, 10, 10])
        XCTAssertEqual(line.glyphs.map(\.style.strikethrough), [false, false, false, false, false, true, true, false, false, false, false, false, true, true, true, true])
        XCTAssertEqual(line.glyphs.map { $0.style.font === small }, (0..<16).map { (8..<12).contains($0) })
        XCTAssertEqual(line.metrics.ascent, font.ascender)
        XCTAssertEqual(breaker.line(at: 12, count: 4).metrics.ascent, small.ascender)
        let part = breaker.line(at: 13, count: 5)
        XCTAssertEqual(part.glyphs.map(\.range.location), [13, 14, 15, 16, 17])
        XCTAssertEqual(part.glyphs.map(\.advance), [10, 10, 10, 10, 10])
        XCTAssertEqual(part.glyphs.map { $0.style.font === small }, [true, true, true, false, false])
    }

    func testAnEllipsisKeepsItsOwnStyle() throws {
        let text = LoomClusterText([.init("one ", style: LoomClusterStyle(font: font)), .init("two three", style: LoomClusterStyle(font: small))])
        let mark = text.mark("\u{2026}", font: font, color: ink)
        for truncation in [.end, .middle, .start] as [LoomTextTruncation] {
            let line = try text.breaker().lastLine(width: 80, truncation: truncation, mark: mark)
            XCTAssertEqual(line.glyphs.filter(\.isToken).map(\.style.color), [ink])
            for glyph in line.glyphs where !glyph.isToken {
                XCTAssertNil(glyph.style.color)
                XCTAssertTrue(glyph.style.font === (glyph.range.location < 4 ? font : small))
            }
            let again = line.cut(to: 50, truncation: truncation, mark: mark)
            XCTAssertEqual(again.glyphs.last { $0.isToken }?.style.color, ink)
        }
    }

    func testTruncatedLinesKeepTheParagraphDirection() {
        let text = content("שלו ab גדה")
        let line = text.breaker().rest(at: 4)
        XCTAssertEqual(line.glyphs.map(\.range.location), [9, 8, 7, 6, 4, 5])
        let cut = line.cut(to: 50, truncation: .end, mark: content("…").breaker().rest(at: 0))
        XCTAssertEqual(cut.glyphs.map { $0.isToken ? -1 : $0.range.location }, [-1, 7, 6, 4, 5])
        XCTAssertEqual(content("שלו\nab ").breaker().line(at: 4, count: 3).glyphs.map(\.x), [0, 10, 20])
    }

    func testTabsReachTheStopsOfTheirLine() {
        func carets(_ text: String, width: CGFloat = 1_000) -> [[CGFloat]] {
            let content = content(text), breaker = content.breaker()
            var lines: [[CGFloat]] = [], start = 0
            while start < content.length {
                let line = breaker.line(at: start, count: breaker.suggestedCount(at: start, width: width))
                start = NSMaxRange(line.characterRange)
                lines.append((line.characterRange.location...start).map { line.caret(at: $0).primary })
            }
            return lines
        }
        XCTAssertEqual(carets("a\tb\tc"), [[0, 10, 28, 38, 56, 66]])
        XCTAssertEqual(carets("\t\tx"), [[0, 28, 56, 66]])
        XCTAssertEqual(carets("abc\tdef\tg", width: 60), [[0, 10, 20, 30, 56], [0, 10, 20, 30, 56], [0, 10]])
        XCTAssertEqual(carets(String(repeating: "\t", count: 14) + "x")[0].suffix(4), [336, 336, 336, 346])
        XCTAssertEqual(carets("\u{5D0}\t\u{5D1}"), [[28, 18, 10, 0]])
        let kerned = content("a\tb", kern: 5).breaker().rest(at: 0)
        XCTAssertEqual(kerned.caret(at: 2).primary, 28)
        let line = content("a\tbcdef").breaker().rest(at: 0)
        XCTAssertEqual(line.cut(to: 60, truncation: .end, mark: content("…").breaker().rest(at: 0)).glyphs.map(\.x), [0, 10, 28, 38, 48])
    }

    #if canImport(AppKit) && canImport(CoreText)
    func testTabsMatchCoreText() {
        for size in [9, 13, 17, 30] as [CGFloat] {
            let font = CTFontCreateWithName("Menlo" as CFString, size, nil)
            for text in ["a\tb\tc", "if x {\n\tlet a = 1\n\t\treturn a\n}", "ab\tcd\tef\tgh\tij", "abcdefgh\tb  \tc", String(repeating: "\t", count: 15) + "x",
                         "ab\t\u{5D0}\u{5D1}\t\u{5D2}", "\u{5D0}\u{5D1}\tcd\t\u{5D2}"] {
                let typesetter = CTTypesetterCreateWithAttributedString(NSAttributedString(string: text, attributes: [.init(kCTFontAttributeName as String): font]))
                let breaker = LoomClusterText.measured(text, font: font) {
                    CGFloat(CTLineGetTypographicBounds(LoomTypesetter.line((text as NSString).substring(with: $0), font: font), nil, nil, nil))
                }.breaker()
                for width in [60, 100, 200, 1_000] as [CGFloat] {
                    var start = 0
                    while start < breaker.length {
                        let count = breaker.suggestedCount(at: start, width: width), note = "\(text) \(size) \(width) \(start)"
                        guard count == CTTypesetterSuggestLineBreak(typesetter, start, Double(width)) else { XCTFail(note); break }
                        let line = breaker.line(at: start, count: count)
                        let reference = CTTypesetterCreateLine(typesetter, CFRange(location: start, length: count))
                        XCTAssertEqual(line.metrics.width, CGFloat(CTLineGetTypographicBounds(reference, nil, nil, nil)), accuracy: 0.05, note)
                        for index in start..<(start + count) where !(text as NSString).substring(with: NSRange(location: index, length: 1)).contains("\n") {
                            let place = line.glyphExtent(of: NSRange(location: index, length: 1))
                            let runs = (CTLineGetGlyphRuns(reference) as? [CTRun]) ?? []
                            let x = runs.lazy.compactMap { run -> CGFloat? in
                                let count = CTRunGetGlyphCount(run)
                                var indices = [CFIndex](repeating: 0, count: count), positions = [CGPoint](repeating: .zero, count: count)
                                CTRunGetStringIndices(run, CFRange(), &indices)
                                CTRunGetPositions(run, CFRange(), &positions)
                                return indices.firstIndex(of: index).map { positions[$0].x }
                            }.first
                            if let place, let x { XCTAssertEqual(place.minX, x, accuracy: 0.05, "\(note) \(index)") }
                        }
                        start += count
                    }
                }
            }
        }
    }
    #endif

    func testKerningAndStylesReachTheClusters() {
        XCTAssertEqual(content("ab", kern: 2).breaker().rest(at: 0).metrics.width, 24)
        var struck = LoomClusterStyle(font: font)
        struck.strikethrough = true
        let text = LoomClusterText([.init("ab", style: LoomClusterStyle(font: font)), .init("", style: struck), .init("cd", style: struck)])
        var ranges: [NSRange] = []
        text.forEachStyle(in: NSRange(location: 1, length: 2)) { range, _ in ranges.append(range) }
        XCTAssertEqual(ranges, [NSRange(location: 1, length: 1), NSRange(location: 2, length: 1)])
        var effective = NSRange()
        XCTAssertEqual(text.style(at: 3, effectiveRange: &effective)?.strikethrough, true)
        XCTAssertEqual(effective, NSRange(location: 2, length: 2))
    }

    #if !(canImport(AppKit) && canImport(CoreText))
    func testACoverLiesOnTheHiddenGlyphsAndOnNoOther() {
        let rows: [(text: String, hidden: String, flush: CGFloat, quoted: Bool)] = [
            ("הקוד הוא 48213 תודה", "48213", 0, false), ("رمز هو 48213 شكرا", "48213", 0, false), ("رمز sunflower است", "sunflower", 0, false), ("טלפון +972-50 שלי", "+972-50", 0, false),
            ("I met דניאל today", "דניאל", 0, false), ("48213 הוא הקוד", "48213", 0, false), ("הקוד לדלת הזאת הוא 48213 תודה", "הוא 48213", 0, false), ("הקוד הוא סוד גדול", "סוד", 0, true),
            ("סוד גדול\nשורה ארוכה יותר", "סוד", 1, false), ("The secret\nand a longer line", "secret", 0.5, false), ("cafe\u{301}", "e", 0, false), ("See you\nThe door code is 48213, come in", "The door code is 48213, come in", 0.5, false)]
        for (text, hidden, flush, quoted) in rows {
            let content = content(text), hidden = (text as NSString).range(of: hidden, options: .literal)
            var options = LoomParagraphOptions()
            (options.penFlush, options.lineLimit) = (flush, 2)
            let shape = LoomParagraph(content, shaped: content, blocks: quoted ? [block(0, content.length)] : []).shape(width: 200, options: options)
            for (line, origin) in zip(shape.lines, shape.glyphOrigins()) {
                for glyph in line.line.glyphs where !glyph.isToken {
                    let middle = CGPoint(x: origin.x + glyph.x + glyph.advance / 2, y: line.frame.minY - 4)
                    XCTAssertEqual(shape.coverRects(for: hidden).contains { $0.rect.contains(middle) }, NSLocationInRange(glyph.range.location, hidden), "\(text) \(glyph.range)")
                }
            }
        }
    }

    func testPortableParagraphPlacesItsLinesOnTheTextGrid() {
        let text = content("one two three")
        let shape = LoomParagraph(text, shaped: text).shape(width: 75)
        XCTAssertEqual(shape.lines.count, 2)
        XCTAssertEqual(shape.lines.map(\.frame.minY), [13, 29])
    }

    func testParagraphsWrapLimitAndDecorateWithoutCoreText() {
        var struck = LoomClusterStyle(font: font)
        struck.strikethrough = true
        let text = LoomClusterText([.init("one two ", style: LoomClusterStyle(font: font)), .init("three", style: struck)])
        let paragraph = LoomParagraph(text, shaped: text, hasDecorations: true)
        let shape = paragraph.shape(width: 75)
        XCTAssertEqual(shape.lines.map(\.range), [NSRange(location: 0, length: 8), NSRange(location: 8, length: 5)])
        XCTAssertEqual(shape.lines.map(\.frame.width), [70, 50])
        XCTAssertEqual(shape.size, CGSize(width: 70, height: 32))
        XCTAssertEqual(shape.decorations.map(\.frame), [CGRect(x: 0, y: 0, width: 50, height: 9)])
        var options = LoomParagraphOptions()
        options.lineLimit = 1
        let limited = paragraph.shape(width: 75, options: options)
        XCTAssertTrue(limited.truncated)
        XCTAssertEqual(limited.lines[0].line.glyphs.last?.isToken, true)
        options.lineLimit = 2
        let broken = LoomParagraph(content("one\ntwo\nsix"), shaped: content("one\ntwo\nsix")).shape(width: 300, options: options)
        XCTAssertTrue(broken.truncated)
        XCTAssertEqual(broken.lines[1].line.glyphs.map(\.isToken), [false, false, false, true])
    }

    func testRulesCoverRightToLeftTextOnTheLastAllowedLine() {
        var struck = LoomClusterStyle(font: font, color: .black)
        struck.strikethrough = true
        var options = LoomParagraphOptions()
        options.lineLimit = 1
        func rules(_ runs: [LoomClusterText.Run], width: CGFloat) -> [CGRect] {
            let text = LoomClusterText(runs)
            return LoomParagraph(text, shaped: text, hasDecorations: true).shape(width: width, options: options).decorations.map(\.frame)
        }
        let plain = LoomClusterStyle(font: font, color: .black)
        XCTAssertEqual(rules([.init("שלום", style: struck)], width: 200), [CGRect(x: 0, y: 0, width: 40, height: 9)])
        XCTAssertEqual(rules([.init("שלום ", style: plain), .init("עולם", style: struck)], width: 200), [CGRect(x: 0, y: 0, width: 40, height: 9)])
        XCTAssertEqual(rules([.init("שלום עולם", style: struck)], width: 60), [CGRect(x: 0, y: 0, width: 50, height: 9)])
        XCTAssertEqual(rules([.init("one ", style: plain), .init("two three", style: struck)], width: 80), [CGRect(x: 40, y: 0, width: 40, height: 9)])
    }
    #endif

    func testTruncatedKeepsTheTokenInsideTheWidth() throws {
        let line = content("abcdefgh").breaker().rest(at: 0), token = content("…").breaker().rest(at: 0)
        func truncated(to width: CGFloat) -> LoomClusterLine? { line.fitted(in: width, truncation: .end, token: { token }) { _ in nil } }
        XCTAssertTrue(truncated(to: 80) === line)
        let cut = try XCTUnwrap(truncated(to: 45))
        XCTAssertEqual(cut.metrics.width, 40)
        XCTAssertEqual(cut.glyphs.map(\.isToken), [false, false, false, true])
        XCTAssertEqual(cut.cut, 3 ..< 8)
        XCTAssertNil(truncated(to: 5))
    }

    func testEveryPathAgreesOnCuttingTheLastLine() throws {
        func paths(_ text: String, box: CGFloat) throws -> [String] {
            let breaker = content(text).breaker(), line = breaker.rest(at: 0), mark = content("\u{2026}").breaker().rest(at: 0)
            func shown(_ result: LoomClusterLine?, _ truncated: Bool = false) -> String {
                let marks = result?.glyphs.filter(\.isToken).count
                return (marks == nil ? "none" : result === mark || marks == result?.glyphs.count ? "mark" : marks == 0 ? "whole" : "cut") + (truncated ? "+" : "")
            }
            let last = try breaker.lastLine(width: box, truncation: .end, mark: mark)
            #if canImport(AppKit) && canImport(CoreText)
            let menlo = CTFontCreateWithName("Menlo" as CFString, 13, nil), original = LoomTypesetter.line(text, font: menlo), token = LoomTypesetter.line("\u{2026}", font: menlo)
            let room = LoomTypesetter.lineWidth(original) * (box / line.metrics.inkWidth), fitted = LoomTypesetter.truncate(original, maxWidth: room, truncation: .end, token: { token })
            let drawn = [fitted.line, LoomTypesetter.truncated(original, width: room, truncation: .end, token: token)].map { result -> String in
                let count = result.map(CTLineGetGlyphCount)
                return count == nil ? "none" : count == CTLineGetGlyphCount(original) ? "whole" : count == CTLineGetGlyphCount(token) ? "mark" : "cut"
            }
            #else
            let fitted = LoomTypesetter.truncate(line, maxWidth: box, truncation: .end, token: { mark })
            let drawn = [shown(fitted.line), shown(LoomTypesetter.truncated(line, width: box, truncation: .end, token: mark))]
            #endif
            return [shown(line.fitted(in: box, truncation: .end, token: { mark }) { _ in nil }), shown(last), drawn[0] + (fitted.truncated ? "+" : ""), drawn[1]]
        }
        XCTAssertEqual(try paths("abcdefgh", box: 80), ["whole", "whole", "whole", "whole"])
        XCTAssertEqual(try paths("abcdefgh", box: 79.75), ["cut", "cut", "cut+", "cut"])
        XCTAssertEqual(try paths("abcdefgh", box: 5), ["none", "whole", "mark+", "none"])
        XCTAssertEqual(try paths("abcdef  ", box: 70), ["whole", "whole", "whole", "whole"])
    }
}
