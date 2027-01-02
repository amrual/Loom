import AppKit
import CoreText
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class ArabicLineTests: XCTestCase {
    private func rows(_ width: Int, _ height: Int, _ draw: (CGContext) -> Void) throws -> [ClosedRange<Int>?] {
        let ctx = try XCTUnwrap(CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: LoomRasterSpace.sRGB, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue))
        draw(ctx)
        let bytes = [UInt8](try XCTUnwrap(ctx.makeImage()?.dataProvider?.data) as Data)
        return (0 ..< width).map { x in
            let inked = (0 ..< height).filter { bytes[($0 * width + x) * 4 + 3] > 100 }
            return inked.first.map { $0 ... inked[inked.count - 1] }
        }
    }

    func testAPlainArabicLineKeepsEveryWordOnTheBaseline() throws {
        var font = FontSpec()
        font.size = 13
        let box = TextSystem(theme: .light).box(for: TextKey(text: "مرحبا كيف حالك اليوم يا صديقي وكيف حال", font: font, lineLimit: 1, align: .start, strike: false, underline: false))
        let line = try XCTUnwrap(box.lines.first), o = try XCTUnwrap(box.origins.first), black = CGColor(gray: 0, alpha: 1)
        for scale in [1, 2] {
            let width = 280 * scale, height = 30 * scale
            let drawn = try rows(width, height) { ctx in
                ctx.translateBy(x: 0, y: CGFloat(height))
                ctx.scaleBy(x: CGFloat(scale), y: -CGFloat(scale))
                box.draw(in: ctx, color: black, height: 30, backingScale: CGFloat(scale))
            }
            let expected = try rows(width, height) { ctx in
                ctx.scaleBy(x: CGFloat(scale), y: CGFloat(scale))
                ctx.setFillColor(black)
                ctx.textPosition = CGPoint(x: o.x, y: 30 - o.y)
                CTLineDraw(line, ctx)
            }
            XCTAssertGreaterThan(expected.compactMap { $0 }.count, 60 * scale)
            let words = (Int(o.x) + 106) * scale ..< (Int(o.x) + 160) * scale
            func extent(_ rows: [ClosedRange<Int>?]) -> [Int] { [rows[words].compactMap { $0?.lowerBound }.min() ?? 0, rows[words].compactMap { $0?.upperBound }.max() ?? 0] }
            for (a, b) in zip(extent(drawn), extent(expected)) { XCTAssertLessThanOrEqual(abs(a - b), 1, "the words to the right of the drifting one at \(scale)") }
        }
    }

    func testOnlyLinesWhoseVerticalAdvancesDriftAreDrawnRunByRun() {
        func line(_ text: String) -> CTLine { CTLineCreateWithAttributedString(NSAttributedString(string: text, attributes: [.font: NSFont.systemFont(ofSize: 13)])) }
        XCTAssertTrue(TextBox.drifts(line("اليوم يا صديقي")))
        for text in ["", "Hello, Wörld fi 12:34", "Привет 👋 你好", "שלום עולם", "नमस्ते", "สวัสดีครับ", "مرحبا"] { XCTAssertFalse(TextBox.drifts(line(text)), text) }
    }
}

private extension TextBox {
    var drawnGlyphs: [[CGGlyph]] {
        lines.map { line in
            (CTLineGetGlyphRuns(line) as? [CTRun] ?? []).flatMap { run -> [CGGlyph] in
                var glyphs = [CGGlyph](repeating: 0, count: CTRunGetGlyphCount(run))
                CTRunGetGlyphs(run, CFRange(location: 0, length: 0), &glyphs)
                return glyphs
            }
        }
    }

    var drawnPositions: [[CGPoint]] {
        lines.map { line in
            (CTLineGetGlyphRuns(line) as? [CTRun] ?? []).flatMap { run -> [CGPoint] in
                var points = [CGPoint](repeating: .zero, count: CTRunGetGlyphCount(run))
                CTRunGetPositions(run, CFRange(location: 0, length: 0), &points)
                return points
            }
        }
    }

    var keptLengths: [Int] {
        lines.dropLast(truncated ? 1 : 0).map { CTLineGetStringRange($0).length }
    }
}

final class ResizeShapingTests: LoomUITestCase {
    private func compare(_ box: TextBox, _ expected: TextBox) {
        XCTAssertEqual(box.size, expected.size)
        XCTAssertEqual(box.origins, expected.origins)
        XCTAssertEqual(box.truncated, expected.truncated)
        XCTAssertEqual(box.drawnGlyphs, expected.drawnGlyphs)
        XCTAssertEqual(box.drawnPositions, expected.drawnPositions)
        XCTAssertEqual(box.lines.map { CTLineGetStringRange($0).length }, expected.lines.map { CTLineGetStringRange($0).length })
    }

    func testTextBoxServesWideningMatchesDirectShaping() throws {
        let system = TextSystem(theme: .light)
        system.sharedBoxes = nil
        let samples = [
            "Short title",
            "12:34",
            "A message that is long enough to wrap onto a second line in a narrow column of a chat list",
            "Line one\nline two is a bit longer\n\nfour",
            "Supercalifragilisticexpialidocious is a long word that cannot break anywhere at all",
            "Hi Supercalifragilisticexpialidocious",
            "self-contained hyphen-words and a/b/c paths in a sentence that wraps across lines",
            "Emoji 👩‍👩‍👧‍👦 and ‘quotes’ — with a dash, and نص عربي mixed in",
            "日本語の文章が折り返されるときのテスト文字列です",
            "**Bold** text with a [link](https://example.com) inside a sentence that wraps",
            "Single line with trailing spaces   ",
        ]
        var widenedHits = 0
        var singleLineHits = 0
        for text in samples {
            for limit in [0, 1, 2] {
                for align in [Align.start, .center, .end] {
                    for markdown in ["", "bold"] {
                        let key = TextKey(text: text, font: FontSpec(), lineLimit: limit, align: align, strike: false, underline: false, markdown: markdown, ink: nil)
                        for baseW in stride(from: CGFloat(60), through: 360, by: 37) {
                            let box = try XCTUnwrap(system.layout(key, width: baseW, generation: nil))
                            for w in stride(from: baseW + 1, through: baseW + 80, by: 1) where box.serves(w) {
                                let direct = try XCTUnwrap(system.layout(key, width: w, generation: nil))
                                XCTAssertEqual(direct.lines.map { CTLineGetStringRange($0).location }, box.lines.map { CTLineGetStringRange($0).location })
                                XCTAssertEqual(direct.lines.map { CTLineGetStringRange($0).length }, box.lines.map { CTLineGetStringRange($0).length })
                                XCTAssertEqual(direct.origins, box.origins)
                                XCTAssertEqual(direct.size, box.size)
                                widenedHits += 1
                                if box.lines.count <= 1 { singleLineHits += 1 }
                            }
                        }
                    }
                }
            }
        }
        XCTAssertGreaterThan(widenedHits, 5000)
        XCTAssertGreaterThan(singleLineHits, 2000)
    }

    func testTruncatedTextBoxServesItsUsedWidthLikeDirectShaping() throws {
        let system = TextSystem(theme: .light)
        system.sharedBoxes = nil
        let samples = [
            "A message that is long enough to wrap onto a second line in a narrow column of a chat list and then keeps going for a while",
            "The quarterly report shows steady growth across regions while analysts expect new markets to open next year with stronger demand",
            "Supercalifragilisticexpialidocious is a long word that cannot break anywhere at all, followed by more words to truncate",
            "self-contained hyphen-words and a/b/c paths in a sentence that wraps across lines and gets cut off at the end of the box",
            "Emoji 👩‍👩‍👧‍👦 and ‘quotes’ — with a dash, and نص عربي mixed in, plus enough trailing words to need three full lines here",
            "日本語の文章が折り返されるときのテスト文字列です。さらに長くするために文章を続けて、三行目で切れるようにします。",
            "**Bold** text with a [link](https://example.com) inside a sentence that wraps and wraps and wraps until it is truncated",
            "Line one\nline two is a bit longer than the first one\n\nfour and five and six",
        ]
        var narrowedHits = 0
        for text in samples {
            for limit in [2, 3] {
                for align in [Align.start, .center, .end] {
                    for markdown in ["", "bold"] {
                        let key = TextKey(text: text, font: FontSpec(), lineLimit: limit, align: align, strike: false, underline: false, markdown: markdown, ink: nil)
                        for baseW in stride(from: CGFloat(60), through: 360, by: 13) {
                            let box = try XCTUnwrap(system.layout(key, width: baseW, generation: nil))
                            guard box.truncated, box.lines.count > 1 else { continue }
                            for w in stride(from: box.size.width, to: baseW, by: 1) {
                                XCTAssertTrue(box.serves(w), "'\(text)' limit=\(limit) base=\(baseW) w=\(w)")
                                let direct = try XCTUnwrap(system.layout(key, width: w, generation: nil))
                                let label = "'\(text)' limit=\(limit) align=\(align) base=\(baseW) w=\(w)"
                                XCTAssertEqual(direct.lines.map { CTLineGetStringRange($0).location }, box.lines.map { CTLineGetStringRange($0).location }, label)
                                XCTAssertEqual(direct.keptLengths, box.keptLengths, label)
                                XCTAssertEqual(direct.drawnGlyphs, box.drawnGlyphs, label)
                                XCTAssertEqual(direct.drawnPositions, box.drawnPositions, label)
                                XCTAssertEqual(direct.origins, box.origins, label)
                                XCTAssertEqual(direct.size, box.size, label)
                                XCTAssertTrue(direct.truncated, label)
                                narrowedHits += 1
                            }
                        }
                    }
                }
            }
        }
        XCTAssertGreaterThan(narrowedHits, 300)
    }

    func testLiveResizeReflowsPlainPreviewsExactlyLikeColdLayout() throws {
        let live = TextSystem(theme: .light)
        let cold = TextSystem(theme: .light)
        live.sharedBoxes = nil
        cold.sharedBoxes = nil
        let samples = [
            "Meeting at 10:15, with a long preview and a tab\there",
            "رسالة جديدة 👩🏽‍💻 and 日本語の文章が折り返される",
            "Café with friends and colleagues",
            "Cafe\u{301} with friends and colleagues",
            "First line\nSecond line followed by a very long word"
        ]
        for width: CGFloat in [210, 85.5, 39, 130, 265, 1, 100] {
            for text in samples {
                for limit in [0, 1, 2] {
                    let key = TextKey(text: text, font: FontSpec(size: 14), lineLimit: limit, align: .center, strike: false, underline: false)
                    let box = try XCTUnwrap(live.layout(key, width: width, generation: nil))
                    let expected = try XCTUnwrap(cold.layout(key, width: width, generation: nil))
                    XCTAssertEqual(box.string.length, text.utf16.count)
                    compare(box, expected)
                }
            }
        }
    }

    func testTypesetterKeptBetweenWidthsMatchesColdShaping() throws {
        let kept = TextSystem(theme: .light)
        kept.sharedBoxes = nil
        let prose = "A **bold** start, a [link](https://example.com) and enough words to wrap over several lines of the bubble"
        let keys = [
            TextKey(text: prose, font: FontSpec(size: 14), lineLimit: 0, align: .start, strike: false, underline: false, markdown: "rich"),
            TextKey(text: prose, font: FontSpec(size: 14), lineLimit: 2, align: .center, strike: true, underline: true),
            TextKey(text: "رسالة طويلة 👩🏽‍💻 日本語の文章が折り返される and a tail that keeps going", font: FontSpec(size: 17), lineLimit: 0, align: .start, strike: false, underline: false),
            TextKey(text: String(repeating: "Cafe\u{301} and more. ", count: 30), font: FontSpec(size: 13), lineLimit: 3, align: .start, strike: false, underline: false, truncation: 1)
        ]
        for theme: LoomTheme in [.light, .dark, .light] {
            kept.theme = theme
            for width: CGFloat in [320, 140, 260, 90, 400, 139] {
                for key in keys {
                    let cold = TextSystem(theme: theme)
                    cold.sharedBoxes = nil
                    let box = try XCTUnwrap(kept.layout(key, width: width, generation: nil))
                    let expected = try XCTUnwrap(cold.layout(key, width: width, generation: nil))
                    compare(box, expected)
                }
            }
        }
    }

    private func shapingKeys() -> [TextKey] {
        let texts = [
            "", "Short", "  Spaces around  ", "Enough plain words to wrap over several lines of the bubble  ",
            "A **bold** start, a [link](https://example.com) and words that wrap",
            "رسالة طويلة 👩🏽‍💻 日本語の文章が折り返される and a tail", "First line\nSecond line that is longer than the first",
            String(repeating: "Long paragraph with many words. ", count: 40)
        ]
        return texts.flatMap { text in
            [(0, 0), (1, 0), (1, 1), (2, 0)].map { (limit: Int, truncation: UInt8) in
                TextKey(text: text, font: FontSpec(size: 14), lineLimit: limit, align: .start, strike: false, underline: false, markdown: text.contains("**") ? "rich" : "", truncation: truncation)
            }
        }
    }

    func testNaturalLineFromTypesetterMatchesDirectLine() throws {
        let system = TextSystem(theme: .light)
        system.sharedBoxes = nil
        let font = system.cachedFont(FontSpec(size: 14))
        for key in shapingKeys() where key.markdown.isEmpty && !key.text.contains("\n") && !key.text.isEmpty {
            let box = try XCTUnwrap(system.layout(key, width: .greatestFiniteMagnitude, generation: nil))
            let direct = LoomCoreTextBackend.Label(key.text, font: font).line
            XCTAssertEqual(box.size.width, ceil(LoomTypesetter.lineWidth(direct)))
            let runs = CTLineGetGlyphRuns(direct) as! [CTRun]
            XCTAssertEqual((CTLineGetGlyphRuns(box.lines[0]) as! [CTRun]).map(CTRunGetGlyphCount), runs.map(CTRunGetGlyphCount))
        }
    }
}
