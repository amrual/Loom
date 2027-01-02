import CLoomHost
@testable import LoomCore
import XCTest
@testable import LoomRenderer
#if canImport(CoreText)
import CoreText
#endif

func prepareDesktopText() {
    XCTAssertNoThrow(try paintedData(CGSize(width: 16, height: 16)) { _ in })
}

private struct SplitMix: RandomNumberGenerator {
    var state: UInt64

    mutating func next() -> UInt64 {
        state &+= 0x9E37_79B9_7F4A_7C15
        var value = state
        value = (value ^ value >> 30) &* 0xBF58_476D_1CE4_E5B9
        value = (value ^ value >> 27) &* 0x94D0_49BB_1331_11EB
        return value ^ value >> 31
    }
}

private func measured(_ text: String, advance: (NSRange) -> CGFloat) -> LoomClusterText {
    var end = 0
    return LoomClusterText(text.map { character in
        let start = end
        end += character.utf16.count
        var style = LoomClusterStyle(font: .systemFont(ofSize: 13))
        style.attachment = advance(NSRange(start..<end))
        return .init(String(character), style: style)
    })
}

private func lineEnds(_ text: String, _ count: (Int) -> Int) -> [Int] {
    var ends: [Int] = []
    while (ends.last ?? 0) < text.utf16.count { ends.append((ends.last ?? 0) + count(ends.last ?? 0)) }
    return ends
}

final class TypesetterTests: TypesetterTestCase {
    private let face = Face(family: Palette.system, size: 14, weight: 400)

    private func labelShaper() throws -> LabelShaper {
        let shaper = LabelShaper(try Palette(file: nil, name: "light")), previous = LoomTextShapers.current
        LoomTextShapers.current = shaper
        addTeardownBlock { LoomTextShapers.current = previous }
        return shaper
    }

    private func block(_ text: String, width: Double = .infinity, limit: Int = 0, _ truncation: Typesetter.Truncation = .end, editing: Bool = false) -> TextBlock {
        type.block(.init(spans: [Span(text: text, face: face)], width: width, limit: limit, truncation: truncation, editing: editing))
    }

    func testRowsKeepTheirMeasuredEdgesAfterDrawingEnds() {
        let text = "short\n\nlast"
        let plain = block(text, width: 400)
        let mixed = block("abc שלום", width: 400)
        XCTAssertNotEqual(plain.id, 0)
        XCTAssertNotEqual(mixed.id, 0)
        let before = plain.rects(0, text.utf8.count)
        XCTAssertEqual(before.count, 2)
        XCTAssertFalse(mixed.rects(0, mixed.end(0)).isEmpty)
        loom_ink_end()
        defer { prepareDesktopText() }
        XCTAssertEqual(plain.rects(0, text.utf8.count), before)
        XCTAssertEqual(plain.rects(1, 3).first?.width, 0)
        XCTAssertTrue(plain.rects(2, 2).isEmpty)
        XCTAssertTrue(plain.rects(5, 7).isEmpty)
        XCTAssertTrue(mixed.rects(0, mixed.end(0)).isEmpty)
    }

    func testATextAskedForBeforeTheWindowHasLettersOnceItIsThere() {
        let key = Typesetter.Key(spans: [Span(text: "Enter your passcode", face: face)], width: .infinity, limit: 1)
        loom_ink_end()
        XCTAssertEqual(type.block(key).id, 0)
        prepareDesktopText()
        let block = type.block(key)
        XCTAssertNotEqual(block.id, 0)
        XCTAssertGreaterThan(block.widths[0], 0)
        XCTAssertTrue(type.block(key) === block)
    }

    private static let samples = ["word", "a", "и", "דג", "7", "12", "https://t.me/a/2", "a/b-c", "кто-то", "בן-אדם", "f(x)$", "$(5)", "天气", "。", "👍", ":)", "...", "!", "( a )", "(", "->", "-v", "№5",
                                  "\u{A0}", "\u{202F}", "\u{2007}", "\u{AD}", "co\u{AD}op", "\u{200B}", "\u{3000}", "\u{2009}", "\t", "\n", "\r\n", "a\u{A0}", " \u{A0} "]

    private static func sample(_ random: inout SplitMix) -> String {
        (0..<Int.random(in: 1...9, using: &random)).map { _ in samples.randomElement(using: &random)! + ["", "", " ", " ", "  "].randomElement(using: &random)! }.joined()
    }

    func testABlockServesOnlyWidthsThatAFreshBlockBreaksAlike() {
        var random = SplitMix(state: 9), served = 0
        for _ in 0..<1500 {
            let text = Self.sample(&random), width = Double.random(in: 10...240, using: &random), limit = Int.random(in: 0...3, using: &random)
            let truncation = [Typesetter.Truncation.end, .clip, .middle, .start, .balance].randomElement(using: &random)!
            let start = Int.random(in: 0..<text.utf16.count, using: &random), quoted = NSRange(location: start, length: Int.random(in: 1...(text.utf16.count - start), using: &random))
            let kern = [0, 0, -0.4, -9].randomElement(using: &random)!, isQuoted = Bool.random(using: &random), indent = Bool.random(using: &random) ? Double.random(in: 0...30, using: &random) : 0
            let quotes = isQuoted ? [Quoted(range: quoted, quote: LoomQuote(id: "q", color: .token("accent")), title: nil)] : []
            func fresh(_ width: Double) -> TextBlock {
                type.block(.init(spans: [Span(text: text, face: face, kern: kern)], quotes: quotes, width: width, limit: limit, truncation: truncation, indent: isQuoted ? 0 : indent))
            }
            let made = fresh(width)
            for other in (0..<8).map({ _ in Double.random(in: 10...260, using: &random) }) + [Double(made.size.width), Double(made.size.width) + 1] where made.layout.serves(CGFloat(other)) {
                served += 1
                XCTAssertEqual(fresh(other).layout.bounds, made.layout.bounds, "\(text.debugDescription) \(limit) \(truncation) \(quotes.map(\.range)) \(kern) \(indent) \(width) \(other)")
            }
            if kern > -1, !made.truncated, truncation != .balance, made.size.width > (isQuoted ? 28 : 0), !text.contains("\t") {
                XCTAssertEqual(fresh(min(width, Double(made.size.width))).layout.bounds, made.layout.bounds, "\(text.debugDescription) \(limit) \(truncation) \(quotes.map(\.range)) \(kern) \(indent) \(width) own width \(made.size.width)")
            }
        }
        XCTAssertGreaterThan(served, 1000)
    }

    #if os(Linux) || os(Windows)
    func testLabelsHaveTheSameLineBreaksOffTheMainThread() throws {
        let shaper = try labelShaper(), done = expectation(description: "breaks")
        let text = LoomClusterText([.init("see https://t.me/a :) and 1/2", style: LoomClusterStyle(font: .systemFont(ofSize: 14)))])
        func ends(_ width: CGFloat) -> [Int]? { LoomStackedLines(text, maxWidth: width)?.lines.map { NSMaxRange($0.characterRange) } }
        XCTAssertEqual([ends(50), ends(62)], [[4, 12, 17, 26, 29], [4, 12, 22, 29]])
        XCTAssertEqual(shaper.readingParts(of: "שלום 12").map(\.level), [1, 2])
        DispatchQueue.global().async {
            XCTAssertEqual([ends(50), ends(62)], [[4, 12, 17, 26, 29], [4, 12, 22, 29]])
            done.fulfill()
        }
        wait(for: [done], timeout: 10)
    }

    func testInvisibleTextHasNoWidthOnAnyThread() throws {
        _ = try labelShaper()
        let done = expectation(description: "widths")
        func widths() -> [CGFloat?] {
            ["\u{3164}", "\u{200B}", "\u{2060}", "\u{FEFF}", "\u{200E}"].map { text in
                LoomStackedLines(LoomClusterText([.init(text, style: LoomClusterStyle(font: .systemFont(ofSize: 14)))]), maxWidth: 200)?.size.width
            }
        }
        XCTAssertEqual(widths(), [0, 0, 0, 0, 0], "main thread")
        DispatchQueue.global().async {
            XCTAssertEqual(widths(), [0, 0, 0, 0, 0], "another thread")
            done.fulfill()
        }
        wait(for: [done], timeout: 10)
    }
    #endif

    func testLabelsHaveTheSameWidthsOffTheMainThread() throws {
        let shaper = try labelShaper(), style = LoomClusterStyle(font: .systemFont(ofSize: 13), kern: 0.25)
        func advances(_ text: String) -> [CGFloat] { shaper.clusters(of: text, style: style).map(\.advance) }
        let texts = ["Look at ", "#samples", "Привет, дом", "שלום 12", "👍 ok\nnext"], shown = texts.map(advances)
        XCTAssertFalse(shown.contains { $0.isEmpty })
        XCTAssertNotEqual(shown[0].first, 13 * 0.68 + 0.25)
        let done = expectation(description: "widths")
        DispatchQueue.global().async {
            DispatchQueue.concurrentPerform(iterations: 40) { XCTAssertEqual(advances(texts[$0 % texts.count]), shown[$0 % texts.count]) }
            done.fulfill()
        }
        wait(for: [done], timeout: 10)
    }

    #if canImport(CoreText)
    func testRandomLinesEndWhereCoreTextEndsThem() throws {
        try XCTSkipIf(ProcessInfo.processInfo.operatingSystemVersion.majorVersion < 27, "Older systems break lines by an earlier edition of the Unicode rules")
        let parts = ["word", "и", "דג", "7", "12", "https://t.me/a/2", "a/b-c", "кто-то", "בן-אדם", "f(x)$", "(12)%", "$(5)", "$(a)", "1,000.50", "10–15", "24/7", "e.g.", "天气", "。", "👍", ":)", ":-(",
                     "...", "!", "?!", "( a )", "->", "-v", "–b", "/help", "&", "=>", "№5", "100%", "[a]+b", "@name", "#tag", "\u{A0}"]
        let font = CTFontCreateWithName("Menlo" as CFString, 12, nil)
        var random = SplitMix(state: 3)
        func typesetter(_ text: String) -> CTTypesetter {
            CTTypesetterCreateWithAttributedString(NSAttributedString(string: text, attributes: [kCTFontAttributeName as NSAttributedString.Key: font]))
        }
        for _ in 0..<3000 {
            let text = (0..<Int.random(in: 2...14, using: &random)).map { _ in parts.randomElement(using: &random)! + ["", " ", " ", " ", "  "].randomElement(using: &random)! }.joined()
            let setter = typesetter(text)
            func width(_ end: Int) -> CGFloat { end == 0 ? 0 : CGFloat(CTLineGetTypographicBounds(CTTypesetterCreateLine(setter, CFRange(location: 0, length: end)), nil, nil, nil)) }
            let breaker = measured(text) { width(NSMaxRange($0)) - width($0.location) }.breaker()
            for _ in 0..<4 {
                let columns = Double.random(in: 60...300, using: &random)
                XCTAssertEqual(lineEnds(text) { breaker.count(at: $0, width: CGFloat(columns)) }, lineEnds(text) { CTTypesetterSuggestLineBreak(setter, $0, columns) }, "\(text.debugDescription) \(columns)")
            }
        }
    }
    #endif

    func testATextLaidOutBeforeIsLaidOutAsByAFreshTypesetter() throws {
        let spans = [Span(text: "Plain text at 12:45\n", face: face), Span(text: "שלום עולם one ", face: face, ink: Ink(1, 0, 0), kern: 0.5),
                     Span(text: "\u{fffc}", face: face, attachment: 17), Span(text: " 日本語のテキスト 👩‍👩‍👧", face: face, gap: 3)]
        for (limit, truncation) in [(0, Typesetter.Truncation.end), (2, .end), (1, .middle)] {
            for width in stride(from: 20.0, through: 340, by: 40) {
                let key = Typesetter.Key(spans: spans, width: width, limit: limit, truncation: truncation)
                let made = type.block(key), alone = try Typesetter(palette: type.palette, images: type.images).block(key)
                XCTAssertEqual(made.size, alone.size)
                XCTAssertEqual(made.truncated, alone.truncated)
                XCTAssertEqual(made.widths, alone.widths)
                XCTAssertEqual(made.baselines, alone.baselines)
                XCTAssertEqual((0..<made.lines).map { made.start($0)..<made.end($0) }, (0..<alone.lines).map { alone.start($0)..<alone.end($0) })
            }
        }
    }

    func testShapingIsSharedBetweenColorsAndForgetsOldText() {
        let shaper = HostTextShaper(), style = shaper.style(face)
        func letters() -> [[CGFloat]] {
            LoomClusterText([.init("shared text\nsecond", style: LoomClusterStyle(font: .systemFont(ofSize: 14)))]).breaker().rest(at: 0).glyphs
                .map { [CGFloat($0.range.location), CGFloat($0.range.length), $0.advance] }
        }
        let first = shaper.width(of: "shared text\nsecond", style: style), shown = letters()
        XCTAssertGreaterThan(first, 0)
        XCTAssertEqual(shown.reduce(0) { $0 + $1[1] }, 18)
        for index in 0..<2048 { _ = shaper.width(of: "\(index)", style: style) }
        XCTAssertEqual(shaper.width(of: "shared text\nsecond", style: style), first)
        XCTAssertEqual(letters(), shown)
    }

    func testALongTextThatKeepsChangingLeavesFewOldCopies() {
        let long = String(repeating: "line\n", count: 40), shown = block(long), title = block("title")
        XCTAssertGreaterThan(shown.lines, 24)
        for step in 1...300 {
            type.sweep()
            type.keep(shown)
            _ = block(long + "\(step)")
            XCTAssertLessThanOrEqual(type.blocks.count, 18)
            if step < 128 { XCTAssertTrue(type.blocks.values.contains { $0 === title }) }
        }
        XCTAssertFalse(type.blocks.values.contains { $0 === title })
        XCTAssertTrue(block(long) === shown)
    }

    private func highlighted(_ text: String, _ range: Range<Int>, width: Double = 120, limit: Int = 2) -> TextBlock {
        let letters = Array(text), accent = Ink(0.2, 0.4, 1)
        let parts = [(letters[..<range.lowerBound], Ink(0, 0, 0)), (letters[range], accent), (letters[range.upperBound...], Ink(0, 0, 0))]
        return type.block(.init(spans: parts.filter { !$0.0.isEmpty }.map { Span(text: String($0.0), face: face, ink: $0.1) }, width: width, limit: limit))
    }

    func testAHighlightThatMovesKeepsTheLineLayout() {
        let text = "The meeting moved, AVATAR ждёт на станции مرحبا بالعالم and then some more words"
        let plain = block(text, width: 120, limit: 2)
        XCTAssertTrue(plain.truncated)
        for start in stride(from: 0, to: text.count - 6, by: 3) {
            let made = highlighted(text, start..<(start + 5))
            XCTAssertFalse(made === plain)
            XCTAssertTrue(made.layout === plain.layout, "\(start)")
            XCTAssertEqual(made.widths, plain.widths, "\(start)")
        }
        XCTAssertFalse(highlighted(text, 4..<9, width: 121).layout === plain.layout)
        XCTAssertFalse(highlighted(text, 4..<9, limit: 3).layout === plain.layout)
        let bold = [Span(text: "The ", face: face), Span(text: String(text.dropFirst(4)), face: Face(family: Palette.system, size: 14, weight: 700))]
        XCTAssertFalse(type.block(.init(spans: bold, width: 120, limit: 2)).layout === plain.layout)
    }

    func testAHighlightInsideAQuoteKeepsItsFramesAndTitle() {
        let before = "Before\n", quoted = "quoted words that wrap onto more lines", after = "\nafter the quote"
        var quote = LoomQuote(id: "q", color: .token("accent"))
        quote.header = "Header"
        let title = Span(text: "Header", face: face, ink: Ink(1, 0, 0))
        let quotes = [Quoted(range: NSRange(location: before.utf16.count, length: quoted.utf16.count), quote: quote, title: title)]
        func made(_ parts: [String]) -> TextBlock {
            let spans = parts.enumerated().map { Span(text: $1, face: face, ink: Ink($0 % 2 == 0 ? 0 : 1, 0, 0)) }
            return type.block(.init(spans: spans, quotes: quotes, width: 140))
        }
        let plain = made([before + quoted + after])
        let lit = made([before + "quoted ", "words", " that wrap onto more lines" + after])
        XCTAssertTrue(lit.layout === plain.layout)
        XCTAssertEqual(lit.quotes.map(\.frame), plain.quotes.map(\.frame))
        XCTAssertEqual(lit.quotes.count, 1)
        XCTAssertTrue(lit.quotes.first?.title === type.block(.init(spans: [title], width: .infinity, limit: 1)))
        XCTAssertEqual(lit.baselines, plain.baselines)
        XCTAssertGreaterThan(plain.lines, 3)
    }

    func testALineLayoutIsForgottenSoonAfterItsTextIsGone() {
        let text = "one two three four five six seven"
        let shown = block(text, width: 90)
        for _ in 0..<400 {
            type.keep(shown)
            type.sweep()
        }
        XCTAssertTrue(highlighted(text, 4..<7, width: 90, limit: 0).layout === shown.layout)
        for _ in 0..<48 { type.sweep() }
        XCTAssertTrue(type.layouts.isEmpty)
        XCTAssertTrue(block(text, width: 90) === shown)
        XCTAssertFalse(highlighted(text, 8..<13, width: 90, limit: 0).layout === shown.layout)
    }

    func testTextsThatDifferOnlyAtTheStartAreKeptApart() {
        let ending = " and then the same words up to the end"
        let wide = block("WWWW" + ending, width: 900), narrow = block("iiii" + ending, width: 900)
        XCTAssertFalse(wide === narrow)
        XCTAssertFalse(wide.layout === narrow.layout)
        XCTAssertGreaterThan(wide.size.width, narrow.size.width)
        XCTAssertTrue(block("WWWW" + ending, width: 900) === wide)
    }

    func testRandomTextsAreLaidOutAsWithoutTheirPaint() throws {
        var random = SplitMix(state: 7)
        let faces = [face, face, face, Face(family: Palette.system, size: 14, weight: 700), Face(family: Palette.system, size: 19, weight: 400)]
        let words = ["the", "AVATAR", "office", "встреча", "на", "مرحبا", "بالعالم", "שלום", "(12:45)", "日本語", "👩‍👩‍👧", "e\u{301}te\u{301}", "-5%", "a\u{a0}b", "\n", "extraordinarily"]
        var shared = 0
        for index in 0..<700 {
            let scalars = Array((0..<Int.random(in: 1...14, using: &random)).map { _ in words.randomElement(using: &random)! }.joined(separator: " ").unicodeScalars)
            var spans: [Span] = [], start = 0
            while start < scalars.count {
                let end = min(scalars.count, start + Int.random(in: 1...12, using: &random))
                var text = String.UnicodeScalarView()
                text.append(contentsOf: scalars[start..<end])
                var span = Span(text: String(text), face: faces.randomElement(using: &random)!, flags: [0, 0, 1, 2, 4].randomElement(using: &random)!, ink: Ink(Double(start % 3) / 2, 0, 0))
                if Int.random(in: 0..<8, using: &random) == 0 { span.kern = 0.5 }
                if Int.random(in: 0..<10, using: &random) == 0 { span.gap = 3 }
                if Int.random(in: 0..<12, using: &random) == 0 { span.attachment = 18 }
                spans.append(span)
                start = end
            }
            let key = Typesetter.Key(spans: spans, width: Double.random(in: 20...260, using: &random), limit: Int.random(in: 0...3, using: &random),
                                     truncation: [.end, .end, .middle, .start, .balance, .clip].randomElement(using: &random)!, indent: [0, 0, 14].randomElement(using: &random)!,
                                     base: Bool.random(using: &random) ? face : nil, editing: Bool.random(using: &random), natural: Bool.random(using: &random))
            let plain = key.unpainted
            if plain.spans.count < spans.count { shared += 1 }
            var rows = [LoomLaidLine](repeating: LoomLaidLine(), count: 16)
            let expected = try Typesetter(palette: type.palette, images: type.images).block(key).layout, made = TextLayout(plain, shaper: type.shaper, rows: &rows)
            XCTAssertEqual(made.size, expected.size, "\(index)")
            XCTAssertEqual(made.truncated, expected.truncated, "\(index)")
            XCTAssertEqual(made.bounds, expected.bounds, "\(index)")
            XCTAssertEqual(made.cuts, expected.cuts, "\(index)")
            XCTAssertEqual(made.baselines, expected.baselines, "\(index)")
            XCTAssertEqual(made.lineMetrics, expected.lineMetrics, "\(index)")
            XCTAssertEqual(made.rightToLeft, expected.rightToLeft, "\(index)")
            XCTAssertEqual(made.ellipsisAt, expected.ellipsisAt, "\(index)")
        }
        XCTAssertGreaterThan(shared, 300)
    }
}
