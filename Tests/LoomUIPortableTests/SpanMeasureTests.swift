import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class SpanMeasureTests: XCTestCase {
    private let source = """
    import text
    state measured = nil
    on measure(spans, font, width) { measured = text.measure(spans, font, width) }
    on size(spans, font, width) { measured = text.size(spans, font, width) }
    on drawingSize(spans, font) { measured = text.drawingSize(spans, font) }
    Text("")
    """

    private let message: [Value] = [
        .record(["text": .string("A ")]),
        .record(["text": .string("🎁"), "emoji": .string("3")]),
        .record(["text": .string(String(repeating: " with a spoiler and a gift", count: 8)), "weight": .string("bold")]),
    ]

    private func runtime(_ environment: LoomEnvironment) throws -> LoomStateSession {
        try XCTUnwrap(LoomHeadlessPage.open(document: LoomCompiler.compile(source), environment: environment, libraries: .standard, trust: .app))
    }

    private func environment() -> LoomEnvironment { LoomUIContext(theme: .light, localize: { $0 }).makeEnvironment() }

    private func answer(_ event: String, _ spans: [Value], font: Value = .int(13), width: Int, in runtime: LoomStateSession) throws -> [Double] {
        XCTAssertTrue(runtime.handle(event, [.list(spans), font, .int(width)]))
        let items = try XCTUnwrap(runtime.value(of: "measured")?.asList, "\(event) has no answer")
        return items.compactMap(\.asDouble)
    }

    #if LOOM_PORTABLE
    func testAPageWithoutARuleAnswersTheTextQueriesNobodyInstalled() throws {
        let queries = LoomStandardLibrary.environmentQueries
        defer { LoomStandardLibrary.environmentQueries = queries }
        (LoomStandardLibrary.environmentQueries["text.measure"], LoomStandardLibrary.environmentQueries["text.lines"]) = (nil, nil)
        let source = "import text\nHStack { if text.measure(\"Topic\", 13) != text.lines(\"Topic\", 13, 100) { Rect() }\n Rect().frame(width: 12, height: 8) }"
        let page = LoomPictureDrawing.Page(document: try LoomCompiler.compile(source))
        page.prepare(state: [:], size: CGSize(width: 40, height: 20), theme: .light)
        XCTAssertEqual(page.size, CGSize(width: 40, height: 20))
    }
    #endif

    func testANarrowerWidthTakesMoreLines() throws {
        let runtime = try runtime(environment())
        let narrow = try answer("measure", message, width: 160, in: runtime), wide = try answer("measure", message, width: 400, in: runtime)
        XCTAssertGreaterThan(wide[2], 1)
        XCTAssertGreaterThan(narrow[2], wide[2])
        XCTAssertGreaterThan(narrow[1], wide[1])
        XCTAssertLessThanOrEqual(narrow[0], 160)
        XCTAssertLessThanOrEqual(wide[0], 400)
    }

    func testEachSpanIsMeasuredInItsOwnFont() throws {
        let runtime = try runtime(environment())
        let text = Value.string("Gifted to Alice")
        let small = try answer("measure", [.record(["text": text])], width: 1000, in: runtime)
        let large = try answer("measure", [.record(["text": text, "size": .int(26)])], width: 1000, in: runtime)
        XCTAssertGreaterThan(large[0], small[0] * 1.5)
    }

    func testTheFirstRunGivesTheLineHeightWhenTheBaseFontIsNotDrawn() throws {
        let layout = try XCTUnwrap(environment() as? LoomSpanTextLayout)
        func size(_ spans: [Value], _ font: Value, _ name: String = "text.measure", width: Value = .null) throws -> [Double] {
            try XCTUnwrap(LoomTextMeasure.hostMeasurement(name, [.list(spans), font, width], layout: layout)?.asList?.compactMap(\.asDouble))
        }
        func height(_ spans: [Value], _ font: Value, _ name: String = "text.measure") throws -> Double { try size(spans, font, name)[1] }
        let large: Value = .record(["text": .string("Balance"), "size": .int(26)]), plain: Value = .record(["text": .string(" of today")])
        let line = try height([.record(["text": .string("Balance")])], .int(26))
        XCTAssertGreaterThan(line, try height([plain], .null))
        for font in [Value.null, .int(13), .record(["size": .int(15)])] {
            for name in ["text.measure", "text.size"] { XCTAssertEqual(try height([large, plain], font, name), line, accuracy: 0.001) }
        }
        XCTAssertEqual(try height([.record(["text": .string("")]), large], .null), line, accuracy: 0.001)
        let words: Value = .record(["text": .string(" of today and of all the days before it")]), wrapped = try size([large, words], .null, width: .int(120))
        XCTAssertGreaterThan(wrapped[2], 1)
        XCTAssertEqual(wrapped[1], line * wrapped[2], accuracy: 0.001)
        XCTAssertEqual(try size([large, plain], .null)[0], try size([large], .null)[0] + size([plain], .int(13))[0], accuracy: 2)
        for size in [9, 26] {
            XCTAssertEqual(try height([plain, .record(["text": .string("other"), "size": .int(size)])], .null), try height([plain], .null), accuracy: 0.001, "\(size)")
        }
    }

    func testSizeAndDrawingSizeAreAnsweredToo() throws {
        let runtime = try runtime(environment())
        let measured = try answer("measure", message, width: 100_000, in: runtime)
        let size = try answer("size", message, width: 100_000, in: runtime)
        XCTAssertEqual(size[0].rounded(.up), measured[0])
        XCTAssertEqual(size.dropFirst(), measured.dropFirst())
        guard LoomStandardLibrary.environmentQueries["text.drawingSize"] == nil else { return }
        XCTAssertTrue(runtime.handle("drawingSize", [.list(message), .int(13)]))
        let drawn = try XCTUnwrap(runtime.value(of: "measured")?.asList?.compactMap(\.asDouble))
        XCTAssertEqual(drawn.map { $0.rounded(.up) }, [size[0], size[1].rounded(.up)])
    }

    func testTheDrawingSizeIncludesTrailingSpaces() throws {
        guard LoomStandardLibrary.environmentQueries["text.drawingSize"] == nil else { return }
        let runtime = try runtime(environment())
        func width(_ text: String) throws -> Double {
            XCTAssertTrue(runtime.handle("drawingSize", [.string(text), .int(13)]))
            return try XCTUnwrap(runtime.value(of: "measured")?.asList?.first?.asDouble)
        }
        for text in ["title", "title  ", "  ", "one\ntitle  ", "title  \r\nab"] {
            XCTAssertEqual(try width(text), Double(text.split(whereSeparator: \.isNewline).map { LoomTextMetrics.width(String($0), font: FontSpec(size: 13)) }.max() ?? 0), accuracy: 0.001, text.debugDescription)
        }
        XCTAssertGreaterThan(try width("title  "), try width("title") + 1)
    }

    func testANewFontSizeOfTheThemeIsMeasuredAgain() throws {
        let environment = try XCTUnwrap(environment() as? ContextEnvironment)
        let runtime = try runtime(environment)
        let spans: [Value] = [.record(["text": .string("Gifted to Alice")])], body = Value.record(["style": .string("body")])
        let before = try answer("measure", spans, font: body, width: 1000, in: runtime)
        environment.theme = LoomTheme(colors: [:], fontSizes: ["body": (30, "regular")], isDark: false)
        let after = try answer("measure", spans, font: body, width: 1000, in: runtime)
        XCTAssertGreaterThan(after[0], before[0] * 1.5)
        XCTAssertGreaterThan(after[1], before[1])
    }

    func testTheDocumentOfAViewMeasuresSpans() throws {
        let app = LoomApplicationPage(id: "spans", document: try LoomCompiler.compile(source), context: .init(theme: .light, localize: { $0 }), initialState: [:], frame: CGRect(x: 0, y: 0, width: 300, height: 100), trust: .app)
        XCTAssertGreaterThan(try answer("measure", message, width: 300, in: try XCTUnwrap(app.platformView?.rowSession))[1], 0)
    }

    func testAnEnvironmentWithoutATextSystemStillGivesNoAnswer() throws {
        try XCTSkipUnless(LoomStandardLibrary.environmentQueries["text.measure"] == nil, "LoomCore measures by itself here")
        let runtime = try runtime(DefaultEnvironment())
        XCTAssertTrue(runtime.handle("measure", [.list(message), .int(13), .int(300)]))
        XCTAssertEqual(runtime.value(of: "measured"), .null)
    }
}
