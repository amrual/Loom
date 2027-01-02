import XCTest
@testable import LoomCore

final class LinkScannerTests: XCTestCase {
    private func detected(_ text: String, mentions: Bool = false, hashtags: Bool = false, commands: Bool = false) -> [String] {
        detectedTextLinks(in: text, mentions: mentions, hashtags: hashtags, commands: commands).map(\.text)
    }

    func testLinksTakePriorityOverMentionsAndHashtags() {
        XCTAssertEqual(detected("Check https://t.me/alice/#tag and @bob #swift /start and https://example.com/@carol", mentions: true, hashtags: true, commands: true).sorted(),
                       ["#swift", "/start", "@bob", "https://example.com/@carol", "https://t.me/alice/#tag"])
        XCTAssertEqual(detected("john@example.com", mentions: true), ["john@example.com"])
    }

    func testLinksEndBeforeThePunctuationAfterThem() {
        XCTAssertEqual(detected("Site: https://example.com/a, mail john@example.com!").sorted(), ["https://example.com/a", "john@example.com"])
    }

    func testEarlierColonsDoNotHideLinksWithoutADot() {
        XCTAssertEqual(detected("Wallet: tc://?domain=Alice"), ["tc://?domain=Alice"])
        #if !canImport(ObjectiveC)
        let cases: [(String, [String])] = [
            ("Wiki: http://localhost/x", ["http://localhost/x"]),
            (":) tg://settings", ["tg://settings"]),
            ("From: Anna, re: the wiki: http://localhost/x", ["http://localhost/x"]),
            ("cc:a/b tg://settings", ["tg://settings"]),
            ("Wiki: a/b, note: c//d", []),
            ("Open: tg://resolve?domain=durov", ["tg://resolve?domain=durov"]),
        ]
        for (text, expected) in cases { XCTAssertEqual(detected(text), expected, text) }
        #endif
    }

    func testTheTextOfEachLinkIsThatOfItsRange() {
        let piece = "👨‍👩‍👧 é #тег😀 @name, 𝒳 https://example.com/путь/😀?q=1 e\u{301} site.рф /go 中文 a.b@mail.org "
        let text = String(repeating: piece, count: 40)
        let links = detectedTextLinks(in: text, mentions: true, hashtags: true, commands: true)
        XCTAssertGreaterThan(links.count, 200)
        for link in links { XCTAssertEqual(link.text, (text as NSString).substring(with: link.range)) }
    }
}
