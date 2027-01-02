import Foundation
import XCTest
@testable import LoomCore

final class TextRunsTests: XCTestCase {
    func testAClearSpanIsTransparentAndAColourThatCannotBeReadIsNone() {
        let rich = LoomSpans.parse(.list(["clear", "none", "red", "", "nope@"].map { .record(["text": .string("a"), "color": .string($0)]) }))
        XCTAssertEqual(rich.runs.map(\.color), [.rgba(0), .rgba(0), .token("red"), nil, nil])
        XCTAssertEqual(LoomSpans.parse(LoomParsedSpans(rich).asValueList()).runs.map(\.color), rich.runs.map(\.color))
    }

    func testEveryFieldOfASpanReachesItsRunAndOtherNamesDoNot() {
        let fields: [String: Value] = [
            "text": .string("a"), "weight": .string("bold"), "italic": .bool(true), "mono": .bool(true), "rounded": .bool(true), "name": .string("Mono"),
            "code": .bool(true), "kern": .double(2), "size": .int(18), "color": .string("accent"), "background": .string("card@0.5"), "backgroundPadding": .int(3),
            "badge": .bool(true), "block": .bool(true), "pill": .bool(true), "strike": .bool(true), "underline": .bool(true), "link": .string("https://a.b"),
            "spoiler": .bool(true), "emoji": .string("7"), "image": .string("star"), "style": .string("title"), "quote": .record(["id": .string("q")]),
        ]
        let others: [String: Value] = Dictionary(uniqueKeysWithValues: fields.map { (String($0.key.reversed()), $0.value) })
        let rich = LoomSpans.parse(.list([.record(fields), .record(others.merging(["text": .string("b")]) { $1 })]))
        var run = LoomRun(location: 0, length: 1)
        (run.weight, run.italic, run.mono, run.rounded, run.fontName) = ("bold", true, true, true, "Mono")
        (run.code, run.kern, run.size, run.color, run.background) = (true, 2, 18, .token("accent"), .alpha(.token("card"), 0.5))
        (run.backgroundPadding, run.badge, run.block, run.pill, run.strike, run.underline) = (3, true, true, true, true, true)
        (run.link, run.spoiler, run.emoji, run.image, run.style) = ("https://a.b", true, "7", "star", "title")
        run.quote = LoomQuote(id: "q", color: .token("accent"))
        XCTAssertEqual(rich, LoomRichText(string: "ab", runs: [run, LoomRun(location: 1, length: 1)]))
        for name in fields.keys where name != "text" {
            let one = LoomSpans.parse(.list([.record(["text": .string("a"), name: fields[name] ?? .null])]))
            XCTAssertFalse(one.runs.first?.isPlain ?? true, name)
        }
    }
}
