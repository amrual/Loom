import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class StyledTextMeasureTests: XCTestCase {
    private let frame = NSRect(x: 0, y: 0, width: 300, height: 120)
    private let source = """
    import text
    func probe() = text.measure("Quarterly report", ["style": "probe"])
    func bold() = text.measure("Quarterly report", ["style": "probe", "weight": "bold"])
    func markdown() = text.measure("Needs [Telegram Premium](premium) **now**", ["size": 13, "markdown": "medium"], 120, 2)
    func middle() = text.measure("A very long middle truncated title", ["size": 13, "truncation": "middle"], 70, 2)
    VStack {
        Text(join([fixed(probe()[0], 4), fixed(probe()[1], 4)], " ")).id("probe")
        Text(fixed(bold()[0], 4)).id("bold")
        Text(join([fixed(markdown()[0], 4), fixed(markdown()[1], 4), fixed(markdown()[2], 4)], " ")).id("markdown")
        Text(join([fixed(middle()[0], 4), fixed(middle()[1], 4), fixed(middle()[2], 4)], " ")).id("middle")
    }
    """

    private func text(_ view: LoomMacPageView, _ id: String) -> String? { view.tree.descendant(id: id)?.style.text }

    private func mount(_ theme: LoomTheme) throws -> LoomMacPageView {
        let document = try Document(data: LoomCompiler.compile(source, trust: .app).encoded())
        let view = openPage(document: document, context: LoomUIContext(theme: theme, localize: { $0 }), frame: frame, trust: .app, rendersInitially: false)
        view.updateNow()
        return view
    }

    private func numbers(_ view: LoomMacPageView, _ id: String) throws -> [Double] {
        try XCTUnwrap(text(view, id)).split(separator: " ").map { try XCTUnwrap(Double($0)) }
    }

    private func measured(_ view: LoomMacPageView) throws -> [Double] { try numbers(view, "probe") }

    private func assertClose(_ a: [Double], _ b: [Double], file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertEqual(a.count, b.count, file: file, line: line)
        for (x, y) in zip(a, b) { XCTAssertEqual(x, y, accuracy: 0.001, file: file, line: line) }
    }

    private func size(_ font: NSFont) -> [Double] {
        let shaped = LoomTextMeasure.shape("Quarterly report", font: font, maxWidth: .greatestFiniteMagnitude, lineLimit: nil)!
        return [Double(shaped.width), Double(shaped.height)]
    }

    func testStyleMeasuresWithTheRendererFontAndFollowsThemeChanges() throws {
        let courier = try XCTUnwrap(NSFont(name: "Courier", size: 20))
        var theme = LoomTheme.light
        theme.nativeFonts["probe"] = courier
        let view = try mount(theme)
        assertClose(try measured(view), size(theme.font(FontSpec(style: "probe"))))
        assertClose(try measured(view), size(courier))

        let georgia = try XCTUnwrap(NSFont(name: "Georgia", size: 11))
        theme.nativeFonts["probe"] = georgia
        view.replaceTheme(theme)
        view.updateNow()
        assertClose(try measured(view), size(georgia))
        XCTAssertNotEqual(size(georgia), size(courier))
    }

    func testStyleWeightVariantAndUnregisteredStyleMatchTheRenderer() throws {
        let regular = try XCTUnwrap(NSFont(name: "Georgia", size: 15))
        let boldFace = try XCTUnwrap(NSFont(name: "Georgia-Bold", size: 15))
        var theme = LoomTheme.light
        theme.nativeFonts["probe"] = regular
        theme.nativeFonts["probe.bold"] = boldFace
        let view = try mount(theme)
        assertClose(try numbers(view, "bold"), [size(boldFace)[0]])

        let unregistered = try mount(.light)
        assertClose(try measured(unregistered), size(LoomTheme.light.font(FontSpec(style: "probe"))))
    }

    func testMarkdownMeasuresTheParsedTextWithBoldInTheMarkdownWeight() throws {
        let view = try mount(.light)
        let parts = try numbers(view, "markdown")
        let base = NSFont.systemFont(ofSize: 13)
        let string = LoomTypesetter.Text([LoomTypesetter.Run("Needs Telegram Premium ", font: base), LoomTypesetter.Run("now", font: NSFont.systemFont(ofSize: 13, weight: .medium))])
        let shaped = try XCTUnwrap(LoomTextMeasure.shape(string, maxWidth: 120, lineLimit: 2))
        assertClose(parts, [Double(shaped.width), Double(shaped.height), Double(shaped.lines.count)])
    }

    func testMiddleTruncationKeepsBothEndsOfTheLastLine() throws {
        let font = NSFont.systemFont(ofSize: 13)
        let middle = try XCTUnwrap(LoomTextMeasure.shape("A very long middle truncated title", font: font, maxWidth: 70, lineLimit: 2, truncation: .middle))
        let end = try XCTUnwrap(LoomTextMeasure.shape("A very long middle truncated title", font: font, maxWidth: 70, lineLimit: 2))
        let lastLine = { (shaped: LoomTextMeasure.Shaped) -> String in
            (CTLineGetGlyphRuns(shaped.lines[1]) as! [CTRun]).map { CTRunGetStringRange($0) }.map { "\($0.location):\($0.length)" }.joined(separator: ",")
        }
        XCTAssertNotEqual(lastLine(middle), lastLine(end))
        let view = try mount(.light)
        assertClose(try numbers(view, "middle"), [Double(middle.width), Double(middle.height), Double(middle.lines.count)])
    }
}
