import CLoomBridge
import Foundation
import XCTest
@testable import LoomCore
#if canImport(AppKit) && canImport(CoreText)
import AppKit
import CoreText
#endif

final class TextFlowTests: XCTestCase {
    #if canImport(AppKit) && canImport(CoreText)
    private let font = LoomFont.systemFont(ofSize: 13)
    #else
    private let font = LoomFont(name: "Fixed", size: 13, ascender: 12, descender: -3, capHeight: 9)
    #endif

    private func breaker(_ text: String) -> LoomClusterBreaker {
        LoomClusterText.measured(text, font: font) { _ in 10 }.breaker()
    }

    private func last(_ text: String, from start: Int = 0, width: CGFloat, _ truncation: LoomTextTruncation) throws -> (shown: String, cut: Range<Int>?) {
        let line = try breaker(text).lastLine(at: start, width: width, truncation: truncation, mark: breaker("…").rest(at: 0))
        let shown = line.glyphs.map { $0.isToken ? "…" : (text as NSString).substring(with: $0.range) }.joined()
        return (shown, line.cut)
    }

    private func wrap(_ breaker: LoomClusterBreaker, _ request: LoomLabelAsk, keeping previous: LoomClusterBreaker.Laid? = nil) throws -> LoomClusterBreaker.Laid {
        var ask = request
        if !ask.fixed { (ask.height, ask.spacing) = (15, 1) }
        return try XCTUnwrap(breaker.lay(ask, rows: max(1, breaker.length), places: breaker.length + 8, keeping: previous) { _, _ in
            self.breaker("…").rest(at: 0)
        })
    }

    func testFlowWrapsIndentsAndStopsAtTheLimit() throws {
        let breaker = breaker("one two three four")
        let flow = try wrap(breaker, .wrapped(width: 75, limit: 2, indent: 20))
        XCTAssertEqual(flow.lines.map(\.characterRange), [NSRange(location: 0, length: 4), NSRange(location: 4, length: 14)])
        XCTAssertEqual(flow.rows.map { CGPoint(x: $0.x, y: $0.y) }, [CGPoint(x: 20, y: 13), CGPoint(x: 0, y: 29)])
        XCTAssertTrue(flow.answer.truncated)
        XCTAssertEqual(flow.lines[1].cut, 10..<18)
        XCTAssertEqual(flow.source?.metrics.width, 140)
        XCTAssertEqual(CGSize(width: flow.answer.width, height: flow.answer.height), CGSize(width: 70, height: 32))
        let grid = LoomLineGrid(ascent: 12, descent: 3, fixedHeight: 20)
        var ask = LoomLabelAsk.wrapped(width: 45, limit: 1, truncation: 4)
        (ask.fixed, ask.height, ask.fixedBaseline) = (true, Double(grid.lineHeight), Double(try XCTUnwrap(grid.fixedBaseline)))
        let clipped = try wrap(breaker, ask)
        XCTAssertTrue(clipped.answer.truncated)
        XCTAssertNil(clipped.lines[0].cut)
        XCTAssertEqual(clipped.rows.map { CGPoint(x: $0.x, y: $0.y) }, [CGPoint(x: 0, y: 14.5)])
        ask.alignment = Align.end.rawValue
        XCTAssertEqual(try wrap(breaker, ask).rows[0].x, 0)
        let empty = try wrap(self.breaker(""), .wrapped(width: 45))
        XCTAssertEqual(CGSize(width: empty.answer.width, height: empty.answer.height), CGSize(width: 0, height: 16))
    }

    func testBalancedTextIsFoundInABoxOfAnyWidth() throws {
        let breaker = breaker("one two three four five six")
        for tenths in 300...2800 {
            let width = CGFloat(tenths) / 10, plain = try breaker.wrapped(.wrapped(width: width)), balanced = try breaker.wrapped(.wrapped(width: width, truncation: 3))
            XCTAssertEqual(balanced.lines.count, plain.lines.count, "\(width)")
            XCTAssertLessThanOrEqual(balanced.lines.map(\.flowWidth).max() ?? 0, plain.lines.map(\.flowWidth).max() ?? 0, "\(width)")
        }
    }

    func testTheLastLineShortensLikeCoreText() throws {
        XCTAssertEqual(try last("one two three", width: 55, .end).shown, "one…")
        XCTAssertEqual(try last("one two three", width: 55, .end).cut, 3..<13)
        XCTAssertEqual(try last("one two three", width: 65, .start).shown, "…three")
        XCTAssertEqual(try last("one two three", width: 75, .start).cut, 0..<8)
        XCTAssertEqual(try last("abcdefgh", width: 60, .middle).shown, "ab…gh")
        XCTAssertEqual(try last("ab\ncd", width: 200, .end).shown, "ab…")
        XCTAssertEqual(try last("ab \ncd", width: 200, .end).cut, 2..<3)
        XCTAssertEqual(try last("abcdef\ngh", width: 45, .end).shown, "abc…")
        XCTAssertEqual(try last("x\nab\ncd", from: 2, width: 200, .end).cut, 4..<4)
        XCTAssertNil(try last("abc", width: 5, .end).cut)
        XCTAssertEqual(try last("abc", width: 5, .end).shown, "a")
    }

    func testRunsThatOnlyDifferInInkAreShapedTogether() {
        let font = LoomFont.loomMonospaced(ofSize: 10 / 0.62, weight: .regular)
        var struck = LoomClusterStyle(font: font), wide = LoomClusterStyle(font: font), image = LoomClusterStyle(font: font)
        struck.strikethrough = true
        wide.kern = 2
        image.attachment = 24
        let other = LoomClusterStyle(font: .loomMonospaced(ofSize: 10 / 0.62, weight: .bold))
        let text = LoomClusterText([.init("ab", style: LoomClusterStyle(font: font)), .init("cd", style: struck), .init("ef", style: wide),
                                    .init("🙂x", style: image), .init("gh", style: other)])
        let line = text.breaker().rest(at: 0)
        XCTAssertEqual(line.glyphs.map(\.style.strikethrough), [false, false, true, true, false, false, false, false, false])
        XCTAssertEqual(line.glyphs[6].range, NSRange(location: 6, length: 3))
        XCTAssertEqual(line.metrics.width, 108)
    }

    func testAnIndentFromTheRightMirrorsTheLines() throws {
        let breaker = breaker("one two three four")
        func flow(_ align: Align, fromRight: Bool) throws -> LoomClusterBreaker.Laid {
            var ask = LoomLabelAsk.wrapped(width: 95, indent: 20)
            (ask.alignment, ask.indentsFromRight) = (align.rawValue, fromRight)
            return try wrap(breaker, ask)
        }
        for (align, mirrored) in [(Align.start, Align.end), (.center, .center), (.end, .start)] {
            let left = try flow(align, fromRight: false), right = try flow(mirrored, fromRight: true)
            XCTAssertEqual(right.answer.width, left.answer.width)
            XCTAssertEqual(right.answer.height, left.answer.height)
            XCTAssertEqual(right.lines.map(\.characterRange), left.lines.map(\.characterRange))
            XCTAssertEqual(right.rows.map(\.x), zip(left.lines, left.rows).map { left.answer.width - $1.x - Double($0.flowWidth) })
        }
        let left = try flow(.start, fromRight: false), trailing = try flow(.end, fromRight: false)
        XCTAssertEqual(left.rows.map(\.x), [20, 0, 0])
        XCTAssertEqual(trailing.rows.map(\.x), trailing.lines.map { trailing.answer.width - Double($0.flowWidth) })
    }

    func testAnIndentLeavesAPointForTheLine() {
        XCTAssertEqual(LoomFirstLineIndent(60, in: 24).left, 23)
        XCTAssertEqual(LoomFirstLineIndent(60, in: 24, fromRight: true).left, 0)
        XCTAssertEqual(LoomFirstLineIndent(60, in: 24, fromRight: true).free(0, 23), 0)
        XCTAssertEqual(LoomFirstLineIndent(60, in: 24, fromRight: true).free(1, 23), 23)
        XCTAssertEqual(LoomFirstLineIndent(60, in: 0).width, 0)
    }

    func testReusedLineKeepsItsDirectionWhenWrappingResumes() throws {
        let text = breaker("אבhello")
        let kept = try wrap(text, .wrapped(width: 20, limit: 1, truncation: 4))
        var ask = LoomLabelAsk.wrapped(from: 2, above: 1, width: 75)
        ask.natural = true
        let flow = try wrap(text, ask, keeping: kept)
        XCTAssertTrue(flow.lines[0] === kept.lines[0])
        XCTAssertEqual(flow.lines.map(\.characterRange), [NSRange(location: 0, length: 2), NSRange(location: 2, length: 5)])
        XCTAssertEqual(flow.rows.map { CGPoint(x: $0.x, y: $0.y) }, [CGPoint(x: 30, y: 13), CGPoint(x: 0, y: 29)])
    }

    func testAForcedBreakAdvancesByAWholeClusterEvenWithoutRoom() throws {
        let text = "A👨🏽‍💻e\u{301}🇬🇧B"
        let breaker = breaker(text)
        for width: CGFloat in [-1, 0, 1] {
            XCTAssertEqual(try breaker.wrapped(.wrapped(width: width)).lines.map { $0.characterRange.length }, text.map { $0.utf16.count })
        }
    }

    func testNoSpaceStandsBesideTheEllipsis() throws {
        let cases: [(String, CGFloat, LoomTextTruncation, String)] = [
            ("abc defg hij", 90, .middle, "abc…hij"), ("abc defg hij", 90, .end, "abc defg…"), ("abc defg hij", 100, .start, "…defg hij"),
            ("abc defg hij", 70, .middle, "abc…hij"), ("abc defg hij", 30, .middle, "a…j"), ("a      b", 70, .middle, "a…b"),
            ("ab 🔥 cd 🔥 ef", 90, .middle, "ab 🔥…🔥 ef"), ("אבג דהוז חטי", 90, .middle, "יטח…גבא"), ("אבג long חטי", 90, .middle, "יטח…גבא"),
        ]
        for (text, width, truncation, expected) in cases {
            let line = try breaker(text).lastLine(width: width, truncation: truncation, mark: breaker("…").rest(at: 0))
            let shown = line.glyphs.map { $0.isToken ? "…" : (text as NSString).substring(with: $0.range) }.joined()
            XCTAssertEqual(shown, expected, "\(truncation) \(width) \(text)")
            XCTAssertEqual(line.flowWidth, CGFloat(expected.count) * 10, "\(truncation) \(width) \(text)")
        }
    }

    #if canImport(AppKit) && canImport(CoreText)
    private func measured(_ text: String) -> LoomClusterBreaker {
        let source = text as NSString, line = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: font]))
        let advances = Dictionary(line.clusters(in: source).map { (source.rangeOfComposedCharacterSequence(at: $0.location).location, $0.extent.maxX - $0.extent.minX) }, uniquingKeysWith: +)
        return LoomClusterText.measured(text, font: font) { advances[$0.location] ?? 0 }.breaker()
    }

    private let texts = [
        "Plain text that is long enough to wrap onto a second and a third line, so that layout is visible.",
        "Read well-known words (twice), then stop: 12.45, 3/4 and 50% are numbers.",
        "one  two   three    four     five",
        "First paragraph is short\nSecond one is longer than the first\n\nLast",
        "日本語のテキストは単語の間に空白がなくても折り返します",
        "Family 👩‍👩‍👧 and 👋🏽 stay whole in résumé lines",
        "Donaudampfschifffahrtsgesellschaftskapitän",
        "שלום עולם זה טקסט ארוך מספיק כדי לעבור שורה",
    ]

    func testPortableLinesMatchCoreText() throws {
        for text in texts {
            let native = LoomTypesetter.Breaker(NSAttributedString(string: text, attributes: [.font: font]))
            let portable = measured(text)
            for width in stride(from: 40, through: 400, by: 7) {
                var ask = LoomLabelAsk.wrapped(width: CGFloat(width))
                (ask.height, ask.spacing) = (15, 1)
                let left = try XCTUnwrap(native.lay(ask))
                let right = try wrap(portable, ask)
                XCTAssertEqual(right.lines.map(\.characterRange), left.lines.map(\.characterRange), "\(text) \(width)")
                XCTAssertEqual(right.rows.map(\.y), left.rows.map(\.y), "\(text) \(width)")
                XCTAssertEqual(right.answer.height, left.found.height, "\(text) \(width)")
                XCTAssertEqual(right.answer.width, left.found.width, accuracy: 1, "\(text) \(width)")
            }
        }
    }

    func testPortableTruncationMatchesCoreText() throws {
        let modes: [(LoomTextTruncation, CTLineTruncationType)] = [(.end, .end), (.start, .start), (.middle, .middle)]
        for text in texts where !text.contains("\n") {
            let attributes: [NSAttributedString.Key: Any] = [.font: font]
            let native = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: attributes))
            let token = CTLineCreateWithAttributedString(NSAttributedString(string: "…", attributes: attributes))
            let portable = measured(text), mark = measured("…").rest(at: 0)
            for width in stride(from: 40, through: 400, by: 7) where native.flowWidth >= CGFloat(width) {
                for (mode, type) in modes {
                    let expected = CTLineCreateTruncatedLine(native, Double(width), type, token)!
                    let line = try portable.lastLine(width: CGFloat(width), truncation: mode, mark: mark)
                    let letter: CGFloat = 16, isRightToLeft = expected.containsRightToLeft
                    XCTAssertEqual(line.flowWidth, expected.flowWidth, accuracy: mode == .middle ? letter * 2 : isRightToLeft ? letter : 1, "\(mode) \(width) \(text)")
                    XCTAssertLessThanOrEqual(line.flowWidth, CGFloat(width), "\(mode) \(width) \(text)")
                    XCTAssertEqual(line.cut?.lowerBound == 0, mode == .start)
                    XCTAssertEqual(line.cut?.upperBound == text.utf16.count, mode == .end)
                }
            }
        }
    }

    func testAnEllipsisInTheMiddleHasNoSpaceBesideItAsInCoreText() throws {
        let attributes: [NSAttributedString.Key: Any] = [.font: font]
        let token = CTLineCreateWithAttributedString(NSAttributedString(string: "…", attributes: attributes))
        for text in ["Annual report 2024 (final).pdf", "Договор № 15 от 25.12.2024.png", "Anna Kowalska – Support", "Family  🔥  (Work)", "안녕하세요 내일 역에서 만나요", "one two three four five six"] {
            let native = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: attributes))
            let portable = measured(text), mark = measured("…").rest(at: 0)
            for width in stride(from: 30, to: Int(native.flowWidth), by: 1) {
                let expected = try XCTUnwrap(CTLineCreateTruncatedLine(native, Double(width), .middle, token))
                let line = try portable.lastLine(width: CGFloat(width), truncation: .middle, mark: mark)
                XCTAssertEqual(line.flowWidth, expected.flowWidth, accuracy: 0.01, "\(width) \(text)")
                let cut = try XCTUnwrap(line.cut), units = Array(text.utf16)
                XCTAssertNotEqual(units[..<cut.lowerBound].last, 0x20, "\(width) \(text)")
                XCTAssertNotEqual(units[cut.upperBound...].first, 0x20, "\(width) \(text)")
            }
        }
    }

    func testTheEllipsisOfAMixedLineStandsWhereCoreTextPutsIt() throws {
        let attributes: [NSAttributedString.Key: Any] = [.font: font]
        let token = CTLineCreateWithAttributedString(NSAttributedString(string: "…", attributes: attributes))
        var compared = 0
        for text in ["ab אבגדהו cd"] {
            let native = CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: attributes))
            let portable = measured(text), mark = measured("…").rest(at: 0)
            func shown(_ width: Int, _ type: CTLineTruncationType) -> String {
                var result = ""
                for run in CTLineGetGlyphRuns(CTLineCreateTruncatedLine(native, Double(width), type, token)!) as! [CTRun] {
                    let count = CTRunGetGlyphCount(run)
                    var indices = [CFIndex](repeating: 0, count: count), glyphs = [CGGlyph](repeating: 0, count: count)
                    CTRunGetStringIndices(run, CFRange(), &indices)
                    CTRunGetGlyphs(run, CFRange(), &glyphs)
                    let face = (CTRunGetAttributes(run) as NSDictionary)[kCTFontAttributeName as String] as! CTFont
                    var dots = CGGlyph(0), unit: UniChar = 0x2026
                    CTFontGetGlyphsForCharacters(face, &unit, &dots, 1)
                    for (index, glyph) in zip(indices, glyphs) { result += glyph == dots ? "…" : (text as NSString).substring(with: NSRange(location: index, length: 1)) }
                }
                return result.filter { $0 != " " }
            }
            func letters(_ text: String) -> [UInt32] { text.unicodeScalars.map(\.value).sorted() }
            for width in stride(from: 24, to: Int(native.flowWidth), by: 1) {
                for (mode, type) in [(LoomTextTruncation.end, CTLineTruncationType.end), (.start, .start), (.middle, .middle)] {
                    let line = try portable.lastLine(width: CGFloat(width), truncation: mode, mark: mark)
                    let left = shown(width, type), right = line.glyphs.reduce(into: "") { $0 += $1.isToken ? "…" : (text as NSString).substring(with: $1.range) }.filter { $0 != " " }
                    guard letters(left) == letters(right) else { continue }
                    compared += 1
                    XCTAssertTrue(right == left || right == shown(width + 4, type), "\(mode) \(width) \(right) \(left)")
                }
            }
        }
        XCTAssertGreaterThan(compared, 0)
    }
    #endif
}
