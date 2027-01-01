import CLoomHost
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class LineHeightTests: DesktopTextTestCase {
    #if !os(macOS)
    private func heights(_ source: String) throws -> [CGFloat] {
        let session = try LoomLayoutSession(document: LoomCompiler.compile("VStack(alignment: .leading) { \(source) }"), measurer: typesetter())
        var found: [CGFloat] = []
        session.layout(in: CGSize(width: 400, height: 900)).forEachDescendant { if $0.kind == .text { found.append($0.frame.height) } }
        return found
    }

    func testSystemTextHasTheDocumentedLines() throws {
        let sizes = (10...26).map { "Text(\"Hg\").font(size: \($0))" }
        XCTAssertEqual(try heights(sizes.joined(separator: "\n")), [12, 14, 15, 16, 17, 19, 21, 22, 23, 24, 25, 28, 29, 30, 31, 32, 34])
        XCTAssertEqual(try heights("Text(\"one\\ntwo\\nthree\").font(size: 15)\nText(\"bold\").font(size: 13, weight: \"bold\")"), [57, 16])
    }

    func testTheFirstBaselineIsWhereLoomUIPutsIt() throws {
        let type = try typesetter()
        for (size, baseline) in zip(10...26, [9, 11, 12, 13, 14, 13, 15, 16, 17, 18, 19, 19, 20, 21, 22, 23, 25]) {
            let session = LoomLayoutSession(document: try LoomCompiler.compile("VStack { Text(\"Hg\").font(size: \(size)) }"), measurer: type)
            var texts: [Element] = []
            session.layout(in: CGSize(width: 400, height: 100)).forEachDescendant { if $0.kind == .text { texts.append($0) } }
            XCTAssertEqual(type.placed(try XCTUnwrap(texts.first)).block.baselines, [Double(baseline)], "\(size)")
        }
    }
    #endif

    func testAccentsAndDescendersAreDrawnInFull() throws {
        func shot(_ text: String, _ modifiers: String) throws -> Data {
            let source = "ZStack(alignment: .topLeading) { Text(\"\(text)\").font(size: 15).color(\"#000000\")\(modifiers) }.fillWidth().fillHeight().background(\"#ffffff\")"
            return try pictureData(source, CGSize(width: 80, height: 60), ["--scale", "2"])
        }
        let text = "ÅẾgj", normal = ".offset(x: 20, y: 20)"
        let type = try typesetter()
        let metrics = type.shaper.metrics(Face(family: Palette.system, size: 15, weight: 400))
        let baseline = LoomLineGrid(ascent: CGFloat(metrics.ascent), descent: CGFloat(metrics.descent), fixedHeight: 40).baseline(0)
        let picture = try shot(text, normal)
        XCTAssertEqual(picture, try shot(text, ".lineHeight(points: 40).offset(x: 20, y: \(33 - baseline))"))
        XCTAssertNotEqual(picture, try shot("", normal))
    }

    func testTheSystemLineGridKeepsTheInkOfEachSizeAtBothScales() throws {
        let type = try typesetter()
        let rows = try (11...26).map { size -> (String, String) in
            let face = Face(family: Palette.system, size: Double(size), weight: 400)
            let metrics = type.shaper.metrics(face)
            let fixed = LoomLineGrid(ascent: CGFloat(metrics.ascent), descent: CGFloat(metrics.descent), fixedHeight: 48)
            let normal = type.line("ÅẾgj Ḧỳ ñ Ḑş", face, Ink(0, 0, 0))
            let top = Double(16 + (size - 11) * 56)
            let lead = "Text(\"ÅẾgj Ḧỳ ñ Ḑş\").font(size: \(size)).color(\"#000000\")"
            let offset = top + (try XCTUnwrap(normal.baselines.first)) - Double(fixed.baseline(0))
            return (lead + ".offset(x: 12, y: \(top))", lead + ".lineHeight(points: 48).offset(x: 12, y: \(offset))")
        }
        func shot(_ lines: [String], scale: Int) throws -> Data {
            let source = "ZStack(alignment: .topLeading) {\n\(lines.joined(separator: "\n"))\n}.fillWidth().fillHeight().background(\"#ffffff\")"
            return try pictureData(source, CGSize(width: 240, height: 900), ["--scale", String(scale)])
        }
        for scale in [1, 2] {
            let picture = try shot(rows.map(\.0), scale: scale)
            XCTAssertEqual(picture, try shot(rows.map(\.1), scale: scale), "scale \(scale)")
            XCTAssertNotEqual(picture, try shot(["Text(\"\")"], scale: scale))
        }
    }

    func testNamedFacesKeepTheHostMetrics() throws {
        let type = try typesetter()
        for family in [Palette.monospaced, Palette.serif] {
            let raw = loom_text_face(family, 15, 400, 0, "")
            let metrics = type.shaper.metrics(Face(family: family, size: 15, weight: 400))
            XCTAssertEqual(metrics.ascent, Double(raw.ascent))
            XCTAssertEqual(metrics.descent, Double(raw.descent))
        }
    }

    func testCaretsSelectionAndLinksMoveOneLineTogether() throws {
        let source = #"""
        state draft = "a\nb\nc"
        VStack {
            TextField("Type", text: $draft).lineLimit(5).font(size: 13).id("draft")
            Text(spans: [["text": "a", "link": "first"], ["text": "\n"], ["text": "b", "link": "second"]]).font(size: 13).id("links")
        }
        """#
        let screen = try open(source, size: CGSize(width: 336, height: 400))
        XCTAssertTrue(screen.focus(on: "draft"))
        screen.frame(screen.size, scale: 1, time: 0)
        let field = try XCTUnwrap(screen.typing), element = try XCTUnwrap(field.element)
        let target = try field.caret(2)
        XCTAssertEqual(target.maxY - (try field.caret(0)).maxY, screen.fieldFont(element).line.advance)
        XCTAssertEqual(try field.caret(2..<3).minY, target.minY)
        XCTAssertEqual(screen.index(field.session, CGPoint(x: target.midX, y: target.midY)), 2)
        let links = try XCTUnwrap(screen.element(withId: "links")), pointed = [8, 24].map { screen.hostedPage?.text(links, at: CGPoint(x: 3, y: $0))?.link }
        XCTAssertEqual(pointed.map { $0?.target }, ["first", "second"])
        XCTAssertEqual(try XCTUnwrap(pointed[1]).frame.minY - XCTUnwrap(pointed[0]).frame.minY, 16)
    }
}
