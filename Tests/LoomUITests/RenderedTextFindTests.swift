import AppKit
import CoreText
import XCTest
import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class RenderedTextFindTests: XCTestCase {
    private var application: NSApplication?

    override func setUp() {
        super.setUp()
        application = NSApp
        if ProcessInfo.processInfo.environment["LOOM_WINDOWLESS_TESTS"] == "1" { XCTAssertNil(application) }
    }

    override func tearDown() {
        XCTAssertTrue(NSApp === application)
        super.tearDown()
    }

    private func view(_ source: String, height: CGFloat = 300) throws -> LoomMacPageView {
        XCTAssertTrue(NSApp === application)
        let document = try LoomCompiler.compile(source, trust: .app)
        let view = openPage(document: document, frame: CGRect(x: 0, y: 0, width: 360, height: height), trust: .app, startsSources: false)
        view.updateNow()
        XCTAssertNil(view.window)
        XCTAssertTrue(NSApp === application)
        return view
    }

    private func text(_ source: String) throws -> LoomMacPageView {
        try view("VStack(alignment: .leading) { \(source) }")
    }

    private func assertFind(_ view: LoomMacPageView, _ expected: [String: Int], segments: [String]? = nil, source: String? = nil, limit: Int = 262_144, omitted: UInt8 = 0, truncated: Bool = false, file: StaticString = #filePath, line: UInt = #line) throws {
        let page = try XCTUnwrap(view.session.handle)
        _ = view.readElements()
        var leaves = try XCTUnwrap(page.observe([.string("findTexts"), .list([]), .bool(true)]))
        var ink: [Value] = []
        while let key = leaves.integer(8) {
            let text = try XCTUnwrap(view.read.elements[UInt64(truncatingIfNeeded: key)])
            ink.append(view.text.foundInk(text.storedStyle, font: text.effectiveFont, foreground: text.effectiveForeground, size: text.frame.size, revealed: false))
        }
        var shown = try XCTUnwrap(page.observe([.string("findGlyphs"), .null, .int(limit), .list(ink)]))
        let generation = try XCTUnwrap(shown.count())
        XCTAssertEqual(shown.byte(), omitted, file: file, line: line)
        let parts = try (0..<XCTUnwrap(shown.count())).map { _ in (try XCTUnwrap(shown.count()), try XCTUnwrap(shown.text())) }
        if let segments { XCTAssertEqual(parts.map(\.1), segments, file: file, line: line) }
        if truncated {
            XCTAssertLessThan(parts.reduce(0) { $0 + $1.1.utf16.count }, 33, file: file, line: line)
            XCTAssertTrue(parts.allSatisfy { !$0.1.contains("hidden") }, file: file, line: line)
        }
        for (query, count) in expected {
            var matches = try XCTUnwrap(page.observe([.string("findMatches"), .int(generation), .string(query)]))
            var ranges: [NSRange] = []
            while let index = matches.count() {
                let start = try XCTUnwrap(matches.count()), length = try XCTUnwrap(matches.count())
                ranges.append(NSRange(location: parts[index].0 + start, length: length))
            }
            XCTAssertEqual(ranges.count, count, query, file: file, line: line)
            if let source, count == 1 { XCTAssertEqual(ranges.first, (source as NSString).range(of: query), file: file, line: line) }
        }
    }

    func testLigaturesCombiningMarksAndWrappedRanges() throws {
        let view = try text("Text(\"office é 😀 first second third fourth\").font(size: 18).frame(width: 115).selectable()")
        try assertFind(view, ["f": 4, "é": 1, "😀": 1, "first second third": 1])
    }

    func testTailHeadMiddleTruncationExcludesTokensAndUndrawnUTF16() throws {
        for mode in ["tail", "head", "middle"] {
            let view = try text("Text(\"PREFIX a long hidden middle SUFFIX\").font(size: 16).lineLimit(1).lineBreak(.\(mode)).frame(width: 125).selectable().id(\"t\")")
            var expected = ["hidden": 0, "…": 0]
            if mode != "middle" {
                expected["SUFFIX"] = mode == "head" ? 1 : 0
                expected["PREFIX"] = mode == "tail" ? 1 : 0
            }
            try assertFind(view, expected, truncated: true)
        }
    }

    func testFindKeepsSourceOffsetsForWrappedAndTruncatedClusters() throws {
        let start = "L e\u{301} 👩🏽‍💻"
        let end = "R office 🚲"
        let padding = String(repeating: " wrap", count: 40)
        let content = start + padding + " hidden " + padding + " " + end
        for mode in ["wrap", "head", "middle", "tail"] {
            let limit = mode == "wrap" ? "" : ".lineLimit(1).lineBreak(.\(mode))"
            let view = try text("Text(\"\(content)\").font(size: 16)\(limit).frame(width: 260).selectable()")
            let first = mode == "head" ? 0 : 1, last = mode == "tail" ? 0 : 1
            try assertFind(view, ["hidden": mode == "wrap" ? 1 : 0, "…": 0, "é": first, "👩🏽‍💻": first, "office": last, "🚲": last], source: content)
        }
    }

    func testQuotedTruncationDoesNotExposeTail() throws {
        let view = try text("Text(spans: [[\"text\": \"visible long quoted secret suffix\", \"quote\": [\"id\": \"q\", \"color\": \"accent\"]]]).lineLimit(1).frame(width: 80).selectable()")
        try assertFind(view, ["v": 1, "secret": 0, "…": 0])
    }

    func testInlineAndSpoilersAreSeparateBoundariesUntilRevealed() throws {
        let view = try text("""
        Text(spans: [["text": "ab"], ["text": "SECRET", "spoiler": true], ["text": "cd"], ["text": "INLINE", "emoji": "emoji"], ["text": "ef"]]).selectable().id("t")
        """)
        try assertFind(view, ["SECRET": 0, "INLINE": 0, "abcd": 0, "cdef": 0], segments: ["ab", "cd", "ef"])
        let frame = try XCTUnwrap(view.pageRect(id: "t"))
        let before = try pixels(view)
        click(view, CGPoint(x: frame.minX + 30, y: frame.midY))
        view.updateNow()
        XCTAssertNotEqual(try pixels(view), before)
        let finder = LoomPageFinder(projection: LoomTextFindProjection())
        for (query, count) in [("SECRET", 1), ("INLINE", 0)] {
            let result = expectation(description: query)
            finder.onResult = { if $0["status"] == "complete" { XCTAssertEqual($0["count"]?.asInt, count); result.fulfill() } }
            finder.find(query, in: view)
            wait(for: [result], timeout: 2)
        }
        XCTAssertTrue(NSApp === application)
    }

    func testCollapsedHiddenOpacityAndTransparentInkExcluded() throws {
        let view = try view("""
        state expanded = false
        VStack(alignment: .leading) {
            Text("visible").selectable()
            if expanded { Text("collapsed").selectable() }
            VStack { Text("hidden child").selectable() }.hidden()
            VStack { Text("transparent parent").selectable() }.opacity(0)
            Text(spans: [["text": "before"], ["text": "invisible", "color": "#00000000"], ["text": "after"]]).selectable()
        }
        """)
        try assertFind(view, ["collapsed": 0, "hidden": 0, "transparent": 0, "invisible": 0, "beforeafter": 0])
        view.runtime.set("expanded", .bool(true))
        XCTAssertTrue(view.hasPendingUpdate)
        view.updateNow()
        try assertFind(view, ["collapsed": 1])
    }

    func testClippingExcludesUndrawnLines() throws {
        let view = try view("""
        VStack(alignment: .leading) {
            ZStack(alignment: .topLeading) {
                Text("visible\nhidden").font(size: 16).selectable().id("t")
            }.frame(width: 100, height: 16).clip().id("clip")
        }
        """)
        try assertFind(view, ["visible": 1, "hidden": 0])
    }

    func testASnapshotKeepsTheSelection() throws {
        let view = try text("Text(\"cat cat\").selectable().id(\"t\")")
        let element = try XCTUnwrap(view.element(id: "t"))
        let point = CGPoint(x: element.frame.minX + 5, y: element.frame.midY)
        send(.leftMouseDown, to: view, point, clicks: 2, at: 1)
        send(.leftMouseUp, to: view, point, clicks: 2, at: 1.1)
        view.updateNow()
        try assertFind(view, ["cat": 2])
        XCTAssertEqual(view.selectedPageText?.text, "cat")
        XCTAssertEqual(view.selectedPageText?.range, NSRange(location: 0, length: 3))
        XCTAssertFalse(view.hasPendingUpdate)
    }

    func testAReplacedTextEndsTheSnapshot() throws {
        let view = try view("state value = \"old target\"\nVStack { Text(value).selectable().id(\"t\") }")
        try assertFind(view, ["target": 1])
        let before = view.renderPasses
        view.runtime.set("value", .string("new text"))
        XCTAssertTrue(view.hasPendingUpdate)
        view.updateNow()
        XCTAssertGreaterThan(view.renderPasses, before)
        try assertFind(view, ["target": 0])
    }

    func testLazyListsReportIncompleteAndRecycleIDs() throws {
        let view = try view("""
        state items = range(0, 1000)
        ScrollView { List(spacing: 0) {
            for i in items key i { Text("row \\(i)").frame(height: 30).selectable().id("row_\\(i)") }
        } }.id("scroll")
        """, height: 100)
        try assertFind(view, ["row 999": 0, "row 0": 1], omitted: 1)
        let before = view.renderPasses
        XCTAssertTrue(view.reveal(id: "row_999", animated: false, flash: false))
        view.updateNow()
        XCTAssertGreaterThan(view.renderPasses, before)
        try assertFind(view, ["row 999": 1], omitted: 1)
    }

    func testFlattenedTextIsSearchableWithoutRebuildingLayout() throws {
        let view = try view("""
        ScrollView { List { for i in range(0, 3) key i {
            VStack(alignment: .leading) { Text("flat \\(i)").id("text_\\(i)") }.padding(8)
        } } }
        """)
        let layouts = view.text.layouts
        let passes = view.renderPasses
        try assertFind(view, ["flat 0": 1])
        XCTAssertEqual(view.text.layouts, layouts)
        XCTAssertEqual(view.renderPasses, passes)
    }

    func testCachedDrawnBoxRemainsSearchableWhenImageIsUnchanged() throws {
        let view = try view("""
        state label = "first"
        VStack {
            HStack(spacing: 0) { Text("needle").padding(h: 4) }.justify(.center).frame(minWidth: 80, height: 24).background(.accent).cornerRadius(12, curve: "drawn").accessibility(label).id("box")
        }
        """)
        let flat = try XCTUnwrap(view.mountedLayer("box"))
        let original = try XCTUnwrap(flat.contents)
        try assertFind(view, ["needle": 1])
        view.runtime.set("label", .string("second"))
        view.updateNow()
        XCTAssertTrue(flat.contents as AnyObject === original as AnyObject)
        try assertFind(view, ["needle": 1])
    }

    func testBoundedSnapshotReportsOmittedWork() throws {
        let view = try text("Text(\"more glyphs than the budget\").selectable()")
        try assertFind(view, [:], segments: [], limit: 2, omitted: 4)

        let styled = try text("""
        Text(spans: [["text": "ab"], ["text": "cd", "color": "#ff0000"]]).selectable()
        """)
        try assertFind(styled, [:], segments: ["ab"], limit: 2, omitted: 4)
    }
}
