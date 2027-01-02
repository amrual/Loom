import XCTest
@testable import LoomCore

final class StringBuiltinTests: XCTestCase {
    static let corpus: [String] = [
        "", "a", "A", "z", "Z", "@", "[", "`", "{", "abc", "ABC", "Hello, World", "hello world", "Anna Ivanova 12", "anna", "chen", "chen 1", "CHEN 12",
        "Bring the slides", "bring", "the s", "  padded  ", " ", "\t", "\t\n x \r\n", "\r\n", "\r", "\n", "a\r\nb", "\r\nb", "a\r", "line\rbreak", "\u{0}", "x\u{0}y",
        "\u{7F}", "\u{1C}x\u{1F}", "\u{B}\u{C}", "ÀÉÎ", "àéî", "straße", "STRASSE", "ß", "İstanbul", "ISTANBUL", "istanbul", "ıi", "Iı", "i\u{307}", "e\u{301}", "é", "É",
        "E\u{301}", "café", "cafe\u{301}", "cafe", "e", "\u{301}", "a\u{301}\u{316}", "a\u{316}\u{301}", "Кот", "кот", "КОТ", "ПРИВЕТ мир", "привет",
        "مرحبا بالعالم", "بالعالم", "שלום עולם", "עולם", "abc שלום", "👨‍👩‍👧‍👦 family", "👨", "👩‍👧", "🇺🇦", "🇺", "a👍🏽b", "👍", "\u{212A}elvin", "\u{212A}",
        "K", "k", ";", "\u{37E}", "x;y", "x\u{37E}y", "\u{1FEF}", "ΟΔΟΣ", "οδος", "Σ", "ǅ", "ǆ", "ﬁ", "FI", "x\u{85}", "\u{85}x\u{85}", "\u{A0}nbsp\u{A0}",
        "\u{2028}", "\u{3000}wide\u{3000}", "\u{200B}zw\u{200B}", "\u{FEFF}bom", "한국어", "\u{1100}\u{1161}\u{11A8}", "日本語テキスト", "Ǆ", "ŉ", "ΐ",
    ]

    func testIdenticalComparesUTF8() {
        for a in Self.corpus {
            for b in Self.corpus {
                XCTAssertEqual(LoomText.identical(a, b), Array(a.utf8) == Array(b.utf8), "\(a.debugDescription) \(b.debugDescription)")
            }
        }
    }
}
