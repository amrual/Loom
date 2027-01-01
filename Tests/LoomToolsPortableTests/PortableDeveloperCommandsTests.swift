import Foundation
import LoomCompiler
import LoomCore
@testable import LoomTools
import LoomUI
import XCTest

final class PortableDeveloperCommandsTests: XCTestCase {
    func testStringSearchKeepsRankLengthAndKeyOrder() {
        let table = ["CHAT": "root", "chat.b": "second", "chat.a": "first",
                     "zchat": "inside", "a": "Chat", "b": "CHAT", "x": "none"]
        let keys = ["CHAT", "chat.a", "chat.b", "zchat", "a", "b"]
        let values = ["root", "first", "second", "inside", "Chat", "CHAT"]
        for limit in [Int.min, -1, 0, 1, 2, 3, 4, 5, 6, 7, Int.max] {
            let hits = LoomPortableFind.matchingStrings("cHaT", in: table, limit: limit)
            XCTAssertEqual(hits.map(\.key), Array(keys.prefix(max(0, limit))))
            XCTAssertEqual(hits.map(\.value), Array(values.prefix(max(0, limit))))
        }
        XCTAssertTrue(LoomPortableFind.matchingStrings(" ... ", in: table).isEmpty)
    }

    func testStringSearchKeepsUnicodeAndSplitWordMatches() {
        let table = ["É.chat": "first", "x.chat.e\u{301}": "second", "a": "é chat", "é": "Chat", "chat": "missing"]
        let hits = LoomPortableFind.matchingStrings("e\u{301}.CHAT", in: table, limit: 4)
        XCTAssertEqual(hits.map(\.key), ["É.chat", "x.chat.e\u{301}", "a", "é"])
        XCTAssertEqual(hits.map(\.value), ["first", "second", "é chat", "Chat"])
        XCTAssertEqual(LoomPortableFind.matchingStrings("É.Chat", in: table, limit: 2).map(\.key), ["É.chat", "x.chat.e\u{301}"])
    }

    func testALongDiffOfWindowsSourcesIsCutAtTheLineLimit() {
        let old = (1 ... 200).map { "Text(\"\($0)\")\r\n" }.joined()
        let new = old.replacingOccurrences(of: "Text", with: "Label")
        let diff = LoomPortableAST.shortDiff(from: old, to: new, name: "screen")
        XCTAssertTrue(diff.hasSuffix("more diff lines"), String(diff.suffix(80)))
        XCTAssertEqual(diff.utf8.filter { $0 == 10 }.count, LoomPortableAST.maxDiffLines)
    }
}
