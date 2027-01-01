#if canImport(AppKit) && canImport(CoreText)
import AppKit
import CoreText
import XCTest
@testable import LoomCore

final class LetterLineBreaksTests: XCTestCase {
    private final class CountedText: NSString, @unchecked Sendable {
        var units: [UInt16] = []
        var reads = 0
        override var length: Int { units.count }
        override func character(at index: Int) -> unichar {
            reads += 1
            return units[index]
        }
        override func copy(with zone: NSZone? = nil) -> Any { self }
    }

    private struct Random {
        var state: UInt64

        mutating func below(_ limit: Int) -> Int {
            state = state &* 6364136223846793005 &+ 1442695040888963407
            return Int((state >> 33) % UInt64(limit))
        }

        mutating func pick<T>(_ values: [T]) -> T { values[below(values.count)] }
    }

    private static let words = ["the", "office", "WAVE", "To", "naïve", "Straße", "Việt", "fi", "I", "это", "Сообщение", "и", "ґанок", "Ώρα", "καλημέρα", "שלום", "א", "العالم",
                                "لا", "پیام", "42", "2024", "3.14", "1,000", "e-mail", "well-known", "l’avion", "don't", "24/7", "example.com"]
    private static let marks = [",", ".", ":", "!", "?", ")", "(", "[", "\"", "'", "“", "”", "‘", "’", "«", "»", "„", "-", "–", "—", "/", "…", "،", "؟", "$", "%", "&", "#", "_", "»,", ".”", "--", "()"]
    private static let rare = ["\u{A0}", "\t", "\r", "\r\n", "\u{2028}", "\u{200B}", "\u{200D}", "\u{200E}", "\u{2060}", "\u{3000}", "\u{AD}", "\u{301}", "\u{64B}", "\u{FFFC}",
                               "😀", "👍🏽", "👨‍👩‍👧", "🇺🇦", "❤️", "1️⃣", "\u{1F3FD}", "中文", "，", "「", "かな", "ー", "한국어", "ไทย", "हिन्दी", "€", "№", "©", "•", "‑", "¿"]
    private static let language = NSAttributedString.Key(kCTLanguageAttributeName as String)
    private static let fonts = ["Helvetica", "Times New Roman", "Menlo", "Hoefler Text", "Geeza Pro", "Arial Hebrew", "Zapfino"].compactMap { NSFont(name: $0, size: 15) } + [.boldSystemFont(ofSize: 11)]

    private func text(_ random: inout Random) -> NSMutableAttributedString {
        var string = ""
        while string.utf16.count < 140 {
            string += random.pick(Self.words)
            if random.below(3) == 0 { string += random.pick(Self.marks) }
            if random.below(12) == 0 { string += random.pick(Self.rare) }
            string += random.below(14) == 0 ? random.pick(["\n", "\n\n", " \n", "\n  ", "  ", ""]) : " "
            if random.below(10) == 0 { string += random.pick(Self.marks) }
        }
        let text = NSMutableAttributedString(string: string, attributes: [.font: NSFont.systemFont(ofSize: 13)])
        for _ in 0 ..< random.below(4) {
            let start = random.below(text.length), range = NSRange(location: start, length: 1 + random.below(text.length - start))
            switch random.below(4) {
            case 0: text.addAttribute(.font, value: random.pick(Self.fonts), range: range)
            case 1: text.addAttribute(.kern, value: random.pick([-0.4, 0.3, 4]), range: range)
            case 2: text.addAttribute(Self.language, value: random.pick(["ja", "zh-Hans", "th", "fi", "en"]), range: range)
            default: text.addAttribute(.foregroundColor, value: NSColor.red, range: range)
            }
        }
        return text
    }

    private func firstLine(_ breaker: LoomTypesetter.Breaker, from start: Int, width: CGFloat) -> Int? {
        breaker.lay(.wrapped(from: start, width: width, limit: 1, truncation: 4))?.rows.first?.length
    }

    private func coreTextCount(_ typesetter: CTTypesetter, from start: Int, width: CGFloat) -> Int {
        let count = CTTypesetterSuggestLineBreak(typesetter, start, Double(width))
        return count > 0 ? count : max(1, CTTypesetterSuggestClusterBreak(typesetter, start, Double(width)))
    }

    func testTheLinesOfALongParagraphReadEachLetterAFewTimes() throws {
        for sentence in ["The quick brown fox jumps over the lazy dog, ", "Съешь же ещё этих мягких французских булок, "] {
            let counted = CountedText()
            counted.units = Array(String(repeating: sentence, count: 100).utf16)
            let text = NSAttributedString(string: counted as String, attributes: [.font: NSFont.systemFont(ofSize: 13)])
            let breaker = LoomTypesetter.Breaker(text)
            counted.reads = 0
            XCTAssertGreaterThan(try XCTUnwrap(breaker.lay(.wrapped(width: 360))).lines.count, 60)
            XCTAssertLessThan(counted.reads, 20 * text.length)
        }
    }

    func testRandomTextsBreakWhereCoreTextBreaksThem() {
        var random = Random(state: 7)
        for _ in 0 ..< 300 {
            let text = text(&random), length = text.length, breaker = LoomTypesetter.Breaker(text), typesetter = CTTypesetterCreateWithAttributedString(text)
            let starts = (1 ..< length).filter { text.mutableString.character(at: $0 - 1) == 0x20 }
            for _ in 0 ..< 150 {
                let start = random.below(4) == 0 ? random.below(length) : random.pick(starts)
                var width = 2 + Double(random.below(3000)) / 10
                if random.below(3) == 0 {
                    let line = CTTypesetterCreateLine(typesetter, CFRange(location: start, length: 1 + random.below(min(60, length - start))))
                    width = CTLineGetTypographicBounds(line, nil, nil, nil) + random.pick([0, -0.0001, 0.0001, -0.0003, 0.0003])
                }
                let count = coreTextCount(typesetter, from: start, width: width), laid = firstLine(breaker, from: start, width: width)
                guard laid == count else {
                    return XCTFail("\(text.string.debugDescription) from \(start) at \(width): \(String(describing: laid)), Core Text \(count)")
                }
            }
        }
    }

    func testStackedRandomTextsBreakWhereCoreTextBreaksThem() {
        var random = Random(state: 11)
        for _ in 0 ..< 300 {
            let text = text(&random), typesetter = CTTypesetterCreateWithAttributedString(text)
            for _ in 0 ..< 8 {
                let width = 2 + Double(random.below(3000)) / 10
                var start = 0, expected: [NSRange] = []
                while start < text.length {
                    let suggested = CTTypesetterSuggestLineBreak(typesetter, start, width)
                    let count = suggested > 0 ? suggested : text.mutableString.rangeOfComposedCharacterSequence(at: start).length
                    expected.append(NSRange(location: start, length: count))
                    start += count
                }
                let stacked = LoomTypesetter.lines(text, maxWidth: CGFloat(width), lineLimit: nil, truncation: .end, mark: LoomTypesetter.Mark(token: CTLine.tokenKey))
                guard stacked?.lines.map(\.characterRange) == expected else { return XCTFail("\(text.string.debugDescription) at \(width)") }
            }
        }
    }

    func testTheTailOfATextBreaksWhereCoreTextBreaksIt() {
        let string = String(repeating: "The quick brown fox jumps over the lazy dog, ", count: 20), from = 45 * 7
        let text = NSAttributedString(string: string, attributes: [.font: NSFont.systemFont(ofSize: 13)])
        let tail = LoomTypesetter.Breaker(tailOf: text, from: from), whole = CTTypesetterCreateWithAttributedString(text)
        for start in from ..< text.length {
            XCTAssertEqual(firstLine(tail, from: start, width: 200), coreTextCount(whole, from: start, width: 200))
        }
        XCTAssertEqual(tail.lay(.wrapped(from: text.length, width: 200))?.lines.count, 0)
    }

    func testUnusualPlacesAndWidthsStayWithCoreText() {
        let text = NSAttributedString(string: String(repeating: "one two three ", count: 12), attributes: [.font: NSFont.systemFont(ofSize: 13)])
        let breaker = LoomTypesetter.Breaker(text), typesetter = CTTypesetterCreateWithAttributedString(text)
        for start in [0, 1, 3, 4, 100, text.length - 1] {
            for width in [-1, 0, 0.5, 1, 1.5, 7, 100, 1e6, .greatestFiniteMagnitude, .infinity] as [CGFloat] {
                XCTAssertEqual(firstLine(breaker, from: start, width: width), coreTextCount(typesetter, from: start, width: width), "\(start) \(width)")
            }
        }
        XCTAssertNil(breaker.lay(.wrapped(width: .nan)))
        XCTAssertEqual(breaker.lay(.wrapped(from: text.length, width: 100))?.lines.count, 0)
    }

    func testParagraphStylesKeepTheLinesOfCoreText() {
        let string = String(repeating: "one two three, four-five ", count: 10)
        for mode in [.byWordWrapping, .byCharWrapping, .byClipping, .byTruncatingTail] as [NSLineBreakMode] {
            let style = NSMutableParagraphStyle()
            style.lineBreakMode = mode
            style.alignment = .right
            let text = NSMutableAttributedString(string: string, attributes: [.font: NSFont.systemFont(ofSize: 13)])
            text.addAttribute(.paragraphStyle, value: style, range: NSRange(location: 40, length: 100))
            let breaker = LoomTypesetter.Breaker(text), typesetter = CTTypesetterCreateWithAttributedString(text)
            for start in 0 ..< text.length {
                XCTAssertEqual(firstLine(breaker, from: start, width: 90), coreTextCount(typesetter, from: start, width: 90), "\(start) \(mode.rawValue)")
            }
        }
    }
}
#endif
