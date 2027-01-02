import Foundation
import XCTest
@testable import LoomCompiler
@testable import LoomCore

final class UnicodeBuiltinsTests: XCTestCase {
    func testGlyphCountTellsWhichEmojiTakeASkinTone() throws {
        #if canImport(AppKit)
        XCTAssertEqual(LoomTextMeasure.glyphCount(""), 0)
        XCTAssertEqual(LoomTextMeasure.glyphCount("👍🏻"), 1)
        XCTAssertEqual(LoomTextMeasure.glyphCount("ab"), 2)
        XCTAssertNil(LoomTextMeasure.glyphCount(String(repeating: "a", count: 5000)))
        #endif
        XCTAssertEqual(LoomLibraries.standard.callPure("text.glyphCount", [.string("👨‍👩‍👧")]), .int(1))
        let runtime = try loomRuntime("import text\nstate inputs = []\nstate out = []\non run { out = map(inputs, v => text.glyphCount(emojiWithSkinTone(v, fromCodepoints([127995]))) == 1) }\nText(\"\")", state: ["inputs": .list(["👍", "✌", "❤", "🧑‍🤝‍🧑", "a"].map(Value.string))], libraries: LoomLibraries.standard)
        _ = runtime.handle("run")
        XCTAssertEqual(runtime.value(of: "out"), .list([.bool(true), .bool(true), .bool(false), .bool(false), .bool(false)]))
    }

    #if canImport(AppKit)
    func testRightToLeftReadsTheFirstGlyphRunsDirection() throws {
        XCTAssertTrue(LoomTextMeasure.rightToLeft("عرض المزيد"))
        XCTAssertTrue(LoomTextMeasure.rightToLeft("שלום עולם"))
        XCTAssertFalse(LoomTextMeasure.rightToLeft("Show more"))
        XCTAssertFalse(LoomTextMeasure.rightToLeft("Ещё"))
        XCTAssertFalse(LoomTextMeasure.rightToLeft(""))
        XCTAssertFalse(LoomTextMeasure.rightToLeft(String(repeating: "ש", count: 5000)))
        XCTAssertEqual(LoomLibraries.standard.callPure("text.rightToLeft", [.string("عرض المزيد")]), .bool(true))
        let runtime = try loomRuntime("import text\nstate inputs = []\nstate out = []\non run { out = map(inputs, v => text.rightToLeft(v) ? 0 : 10) }\nText(\"\")", state: ["inputs": .list(["Show more", "عرض المزيد"].map(Value.string))], libraries: LoomLibraries.standard)
        _ = runtime.handle("run")
        XCTAssertEqual(runtime.value(of: "out"), .list([.int(10), .int(0)]))
    }
    #endif
}
