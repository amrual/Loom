import XCTest
import LoomApp; @testable import LoomCore

final class MarkdownMarkerTests: XCTestCase {
    private let markers = ["*", "[", "`", "~~", "||", "\\"]

    private func assertScanCovers(_ text: String, file: StaticString = #filePath, line: UInt = #line) {
        if markers.contains(where: { text.contains($0) }) {
            XCTAssertTrue(LoomRichMarkdown.mayHoldMarkers(text, rich: true), text.debugDescription, file: file, line: line)
        }
        for bold in [false, true] {
            XCTAssertEqual(LoomMarkdown.needsParsing(text, bold: bold), text.utf8.contains(UInt8(ascii: "[")) || (bold && text.contains("**")), text.debugDescription, file: file, line: line)
        }
    }

    func testEveryScalarThatSearchesLikeAMarkerIsFound() {
        var alike: [UInt32] = []
        for value in UInt32(0x20)...0x2FFFF {
            guard let scalar = Unicode.Scalar(value) else { continue }
            let text = String(Character(scalar))
            let found = ["*", "[", "`", "~", "|", "\\"].contains { text.contains($0) }
            if found { alike.append(value) }
            if found != LoomRichMarkdown.mayHoldMarkers(text, rich: true) { XCTFail(String(value, radix: 16)) }
        }
        XCTAssertTrue(Set("*[`~|\\".unicodeScalars.map(\.value)).isSubset(of: alike))
    }

    func testTheScanNeverMissesWhatTheSearchFinds() {
        let pieces = markers + ["~", "|", "**", "](", "a", " ", "привет", "é", "e\u{301}", "\u{301}", "\u{1FEF}", "\u{1FEE}", "⭐", "👩‍👩‍👧‍👧", "\u{FE0F}", "\u{20E3}", "שלום", "\r\n", "＊", "ὯὯ", "\u{0}"]
        var state: UInt64 = 9
        func next(_ limit: Int) -> Int {
            state = state &* 6_364_136_223_846_793_005 &+ 1_442_695_040_888_963_407
            return Int((state >> 33) % UInt64(limit))
        }
        for _ in 0..<20_000 { assertScanCovers((0..<next(7)).map { _ in pieces[next(pieces.count)] }.joined()) }
    }
}
