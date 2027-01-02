import CoreText
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

func isolatedTextSystem(_ theme: LoomTheme = .light) -> TextSystem {
    let system = TextSystem(theme: theme)
    system.sharedBoxes = nil
    return system
}

final class NativeTypesetterTests: LoomUITestCase {
    private let sentence = "Words, numbers 1 234 and قريب من المحطة 日本語 go on until the line is full. "

    private func key(_ text: String, limit: Int = 0) -> TextKey {
        TextKey(text: text, font: FontSpec(size: 14), lineLimit: limit, align: .start, strike: false, underline: false)
    }

    private func streamed(_ text: String) -> TextKey {
        var key = key("")
        key.spans = .list([.record(["text": .string(text)])])
        return key
    }

    private func assertSame(_ box: TextBox, _ expected: TextBox, line: UInt = #line) {
        assertTextGeometry(box, expected, line: line)
        XCTAssertEqual(box.lines.map(\.characterRange), expected.lines.map(\.characterRange), line: line)
    }

    private func compare(_ kept: TextSystem, _ key: TextKey, _ width: CGFloat, line: UInt = #line) throws {
        let box = try XCTUnwrap(kept.layout(key, width: width, generation: nil))
        assertSame(box, try XCTUnwrap(isolatedTextSystem().layout(key, width: width, generation: nil)), line: line)
    }

    func testTypesetterReuseAcrossWidthsLimitsAndChangedText() throws {
        let long = String(repeating: sentence, count: 30)
        let short = String(repeating: sentence, count: 3)
        XCTAssertGreaterThan(long.utf16.count, 1_024)
        let cases: [([(TextKey, CGFloat)], Int)] = [
            ([(key(long), 420), (key(long), 300), (key(long), 361)], 1),
            ([(key(short, limit: 2), 330), (key(short, limit: 4), 196), (key(short), 250)], 1),
            ([(key(long), 300), (key("A" + long), 300)], 2)
        ]
        for (requests, misses) in cases {
            let kept = isolatedTextSystem()
            for (key, width) in requests {
                try compare(kept, key, width)
            }
            XCTAssertEqual(kept.typesetterMisses, misses)
        }
    }

    func testAStreamedTailIsTypesetOnceForItsWidths() throws {
        let kept = isolatedTextSystem()
        let text = String(repeating: "Words and numbers go on until the line is full. ", count: 40)
        for width: CGFloat in [420, 300] { _ = try XCTUnwrap(kept.layout(streamed(text), width: width, generation: nil)) }
        XCTAssertEqual(kept.typesetterMisses, 1)
        for length in [1_300, 1_340, 1_420, 1_500] {
            let before = kept.typesetterMisses
            let key = streamed(String(text.prefix(length)))
            for width: CGFloat in [420, 300] {
                try compare(kept, key, width)
            }
            XCTAssertLessThanOrEqual(kept.typesetterMisses - before, 2)
        }
    }

    func testEveryGrowthOfSeveralParagraphsMatchesAFullLayout() throws {
        let starts = ["Words go on. ", "- a point with 12 words ", "3. ", "\u{05E9}\u{05DC}\u{05D5}\u{05DD} ", "\u{1F44D} ", "\u{041F}\u{0440}\u{0438}\u{0432}\u{0435}\u{0442} ", "", "42 "]
        let words = ["plain words ", "\u{0645}\u{0631}\u{062D}\u{0628}\u{0627} ", "\u{65E5}\u{672C}\u{8A9E} ", "1,234 ", "well-known ", "(\u{05D0}\u{05D1}) "]
        for width: CGFloat in [180, 420] {
            let kept = isolatedTextSystem()
            var text = ""
            for step in 0..<240 {
                if step % 11 == 0 { text += (step == 0 ? "" : "\n") + starts[step / 11 % starts.count] }
                text += words[(step * 7 + step / 5) % words.count]
                try compare(kept, streamed(text), width)
            }
        }
    }

    func testAParagraphKeepsItsLinesOnlyAfterItsDirectionIsKnown() throws {
        let kept = isolatedTextSystem()
        let before = String(repeating: "Words and numbers go on until the line is full. ", count: 12) + "\n"
        let numbers = String(repeating: "12 34 - 56 ", count: 30)
        for text in [before + numbers, before + numbers + "\u{05E9}\u{05DC}\u{05D5}\u{05DD}", before + numbers + "\u{05E9}\u{05DC}\u{05D5}\u{05DD} 78"] {
            try compare(kept, streamed(text), 300)
        }
    }

    func testAGrowingParagraphKeepsTheLinesOfTheParagraphsBeforeIt() throws {
        let kept = isolatedTextSystem()
        let paragraph = String(repeating: "Words and numbers go on until the line is full. ", count: 6)
        let text = String(repeating: paragraph + "\n", count: 8) + "- Another"
        let first = try XCTUnwrap(kept.layout(streamed(text), width: 300, generation: nil))
        let grown = try XCTUnwrap(kept.layout(streamed(text + " word"), width: 300, generation: nil))
        XCTAssertGreaterThanOrEqual(zip(first.lines, grown.lines).prefix { $0 === $1 }.count, first.lines.count - 3)
    }

    func testAShorterTailIsNotTakenForAnEarlierStart() throws {
        let kept = isolatedTextSystem()
        let text = String(repeating: "Words and numbers go on until the line is full. ", count: 40)
        _ = try XCTUnwrap(kept.layout(streamed(String(text.prefix(1_500))), width: 420, generation: nil))
        let grown = streamed(String(text.prefix(1_540)))
        _ = try XCTUnwrap(kept.layout(grown, width: 420, generation: nil))
        try compare(kept, grown, 220)
        XCTAssertEqual(kept.typesetterMisses, 3)
    }

    func testATailIsTypesetWithoutTheTextBeforeIt() throws {
        let text = String(repeating: "Words and numbers go on until the line is full. ", count: 200)
        for length in [700, 1_500, 9_000] {
            let kept = isolatedTextSystem()
            _ = try XCTUnwrap(kept.layout(streamed(String(text.prefix(length))), width: 300, generation: nil))
            let last = try XCTUnwrap(kept.layout(streamed(String(text.prefix(length + 40))), width: 300, generation: nil)?.lines.last)
            let shaped = CTLineGetStringRange(last)
            XCTAssertEqual(NSMaxRange(last.characterRange), length + 40)
            XCTAssertLessThan(shaped.location + shaped.length, 450)
        }
    }

    func testAShortStreamedTextKeepsItsFirstLinesAtAnotherWidth() throws {
        let text = String(repeating: "Words and numbers go on until the line is full. ", count: 22)
        for (length, step) in [(400, 12), (700, 40), (980, 44)] {
            let kept = isolatedTextSystem()
            _ = try XCTUnwrap(kept.layout(streamed(String(text.prefix(length))), width: 300, generation: nil))
            let grown = streamed(String(text.prefix(length + step)))
            for width: CGFloat in [300, 420, 220, .greatestFiniteMagnitude] {
                try compare(kept, grown, width)
            }
            XCTAssertEqual(kept.typesetterMisses, 3)
        }
    }

    private static let waves = (0..<120).map { (step: Int) -> CGFloat in (280 + 130 * sin(CGFloat(step) / 9)).rounded() }
    private static let jumps = (0..<40).map { (step: Int) -> CGFloat in CGFloat(step * 97 % 260 + 140) }
    private static let widths = waves + jumps + (0..<40).map { (step: Int) -> CGFloat in CGFloat(330 + step) }

    func testATextAtManyWidthsKeepsTheLinesThatBreakAsBefore() throws {
        let long = String(repeating: sentence, count: 4)
        var colored = key("", limit: 2)
        colored.spans = .list([.record(["text": .string("Ines: "), "color": .string("text")]), .record(["text": .string(long), "color": .string("secondary")])])
        for (key, least) in [(key(long), 60), (key(long, limit: 2), 60), (key("First line\n" + long, limit: 3), 60), (key(sentence, limit: 2), 20), (colored, 60)] {
            let text = isolatedTextSystem()
            var last: TextBox?, kept = 0
            for width in Self.widths {
                let box = try XCTUnwrap(text.box(for: key, width: width)), fresh = try XCTUnwrap(isolatedTextSystem().layout(key, width: width, generation: nil))
                assertSame(box, fresh)
                XCTAssertEqual(box.string, fresh.string)
                if let last, last !== box { kept += zip(box.lines, last.lines).filter { $0 === $1 }.count }
                last = box
            }
            XCTAssertGreaterThan(kept, least)
        }
    }

    func testATextAtAnotherWidthDoesNotContinueItself() throws {
        let long = String(repeating: sentence, count: 4)
        var colored = key("")
        colored.spans = .list([.record(["text": .string("Ines: "), "color": .string("text")]), .record(["text": .string(long), "color": .string("secondary")])])
        for key in [key(long), colored] {
            let text = isolatedTextSystem()
            var last: TextBox?, shared = 0
            for width in Self.widths {
                let box = try XCTUnwrap(text.box(for: key, width: width))
                if let last, last !== box, box.lines.count > 2, last.lines.count > 2, box.lines[0] === last.lines[0] {
                    shared += 1
                    XCTAssertFalse(box.continues(last))
                    XCTAssertFalse(last.continues(box))
                }
                last = box
            }
            XCTAssertGreaterThan(shared, 20)
        }
    }

    func testAWiderTextWithTheSameLinesIsTheSameLayout() throws {
        for key in [key(String(repeating: sentence, count: 4)), key(String(repeating: sentence, count: 4), limit: 2)] {
            let kept = isolatedTextSystem()
            var last = try XCTUnwrap(kept.box(for: key, width: 180)), same = 0
            for step in 1...240 {
                let box = try XCTUnwrap(kept.box(for: key, width: 180 + CGFloat(step)))
                assertSame(box, try XCTUnwrap(isolatedTextSystem().layout(key, width: 180 + CGFloat(step), generation: nil)))
                if box === last { same += 1 }
                last = box
            }
            XCTAssertGreaterThan(same, 80)
        }
    }

    func testAKeptTextTakesTheColorsOfANewTheme() throws {
        let kept = isolatedTextSystem()
        var colored = key("")
        colored.spans = .list([.record(["text": .string(String(repeating: sentence, count: 3)), "color": .string("accent")])])
        let widths: [CGFloat] = [260, 263, 266, 300, 303, 306]
        for (index, width) in widths.enumerated() {
            if index == 3 { kept.theme = .dark }
            let fresh = isolatedTextSystem(index < 3 ? .light : .dark)
            let box = try XCTUnwrap(kept.box(for: colored, width: width)), expected = try XCTUnwrap(fresh.layout(colored, width: width, generation: nil))
            assertSame(box, expected)
            XCTAssertEqual(box.singleInk, expected.singleInk)
        }
    }
}
