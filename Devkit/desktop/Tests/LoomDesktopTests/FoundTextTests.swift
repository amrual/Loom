import LoomApp; @testable import LoomDesktop
@testable import LoomRenderer
import Foundation
import LoomCompiler
import LoomCore
import XCTest
import LoomNavigation
@testable import LoomUI

final class FoundTextTests: DesktopTextTestCase {
    private typealias Glyph = (range: NSRange, rect: CGRect, line: Int)

    private func screen(_ source: String, size: CGSize = CGSize(width: 400, height: 100)) throws -> Screen {
        try open(source, size: size)
    }

    private func read(_ source: String, revealed: Bool = false) throws -> (text: String, glyphs: [Glyph], placed: Typesetter.Placed) {
        let screen = try screen("VStack(alignment: .leading) { \(source).id(\"text\") }"), text = try XCTUnwrap(screen.element(withId: "text"))
        let placed = screen.type.placed(text), glyphs = placed.glyphs(revealed: revealed)
        return (glyphs.map { (placed.string as NSString).substring(with: $0.range) }.joined(), glyphs, placed)
    }

    func testEveryDrawnCharacterHasItsPlaceInTheText() throws {
        for line in ["plain text", "Cafe\u{301} 👩‍👧 déjà", "שלום עולם", "one שלום two", "a  b "] {
            let (text, glyphs, placed) = try read("Text(\"\(line)\").frame(width: 400, height: 40)")
            XCTAssertEqual(text, line)
            XCTAssertEqual(glyphs.map(\.range.location), glyphs.map(\.range.location).sorted())
            var byte = 0
            for (character, glyph) in zip(line, glyphs) {
                let rect = try XCTUnwrap(placed.rects(byte..<byte + character.utf8.count).first, "\(character) of \(line)")
                byte += character.utf8.count
                XCTAssertEqual(glyph.rect.minX, rect.minX, accuracy: 0.01, "\(character) of \(line)")
                XCTAssertEqual(glyph.rect.width, rect.width, accuracy: 0.01, "\(character) of \(line)")
                XCTAssertEqual(glyph.rect.midY, rect.midY, accuracy: rect.height / 2)
            }
        }
    }

    func testLinesKeepTheirOrderAndABreakHasNoWidth() throws {
        let (text, glyphs, placed) = try read("Text(\"one\\ntwo three four five\\nsix\").frame(width: 60, height: 100)")
        XCTAssertGreaterThanOrEqual(placed.block.lines, 3)
        XCTAssertEqual(text, "one\ntwo three four five\nsix")
        XCTAssertEqual(glyphs.map(\.line), glyphs.map(\.line).sorted())
        XCTAssertEqual(glyphs[3].rect.width, 0)
        XCTAssertEqual(glyphs[3].line, 0)
        XCTAssertEqual(Set(glyphs.map(\.line)), Set(0..<placed.block.lines))
        XCTAssertLessThan(glyphs[0].rect.minY, try XCTUnwrap(glyphs.last).rect.minY)
    }

    func testCutTextIsNotFound() throws {
        for (mode, start, end) in [("tail", true, false), ("head", false, true), ("middle", true, true)] {
            let (text, _, placed) = try read("Text(\"start a very long hidden middle part end\").lineLimit(1).truncation(.\(mode)).frame(width: 110, height: 30)")
            XCTAssertTrue(placed.block.truncated)
            XCTAssertFalse(text.contains("hidden middle"), "\(mode): \(text)")
            XCTAssertEqual(text.hasPrefix("start"), start, "\(mode): \(text)")
            XCTAssertEqual(text.hasSuffix("end"), end, "\(mode): \(text)")
        }
        XCTAssertEqual(try read("Text(\"first\\nsecond\\nthird\").lineLimit(2).frame(width: 300, height: 60)").text.prefix(8), "first\nse")
    }

    func testCoveredAndClearTextIsLeftOut() throws {
        let spans = "Text(spans: [[\"text\": \"open \"], [\"text\": \"secret\", \"spoiler\": true], [\"text\": \" clear\", \"color\": \"#ff000000\"], [\"text\": \" end\"]]).frame(width: 400, height: 40)"
        let covered = try read(spans)
        XCTAssertEqual(covered.text, "open  end")
        XCTAssertEqual(covered.glyphs.last?.range, NSRange(location: 20, length: 1))
        let screen = try screen(spans), text = try XCTUnwrap(screen.runtime.root)
        XCTAssertFalse(screen.type.spoilers.reveals(text))
        screen.type.spoilers.reveal(text)
        XCTAssertTrue(screen.type.spoilers.reveals(text))
        XCTAssertEqual(try read(spans, revealed: true).text, "open secret end")
        XCTAssertTrue(try read("Text(\"\").frame(width: 40, height: 40)").glyphs.isEmpty)
        XCTAssertTrue(try read("Text(\"needle\").foreground(\"#00000000\").frame(width: 100, height: 40)").glyphs.isEmpty)
        XCTAssertEqual(try read("Text(\"needle\").foreground(\"#000000ff\").frame(width: 100, height: 40)").text, "needle")
    }

    func testEveryLetterOfALigatureHasAPlace() throws {
        let (text, glyphs, placed) = try read("Text(\"office fix\").frame(width: 200, height: 40)")
        XCTAssertEqual(text, "office fix")
        XCTAssertTrue(glyphs.allSatisfy { $0.rect.width > 0 }, "\(glyphs.map(\.rect.width))")
        XCTAssertEqual(try XCTUnwrap(glyphs.map(\.rect.maxX).max()), CGFloat(placed.block.widths[0]), accuracy: 0.01)
    }

    func testALongLineAndManyMarksAreReadInLinearTime() throws {
        let type = try screen("Text(\"a\")").type, letters = String(repeating: "ab", count: 50_000), face = type.palette.face(FontSpec())
        let block = type.block(.init(spans: [Span(text: letters, face: face)], width: .infinity, limit: 1))
        func read(_ content: Typesetter.Content) -> Int {
            Typesetter.Placed(content: content, block: block, align: .start, width: block.widths[0], origin: .zero).glyphs(revealed: false).count
        }
        let started = LoomHostClock.now
        XCTAssertEqual(read(.init(spans: [Span(text: letters, face: face)], marks: [])), 100_000)
        XCTAssertEqual(read(.init(spans: letters.map { Span(text: String($0), face: face) }, marks: (0..<50_000).map { Mark(start: $0 * 2 + 1, end: $0 * 2 + 2, spoiler: true, shown: 0) })), 50_000)
        XCTAssertLessThan(LoomHostClock.now - started, 10)
    }

    func testASpoilerIsCoveredWhenItLeavesOrChanges() throws {
        let screen = try screen("""
        state word = "secret"
        VStack { Text(spans: [["text": word, "spoiler": true]]).id("text")  if word != "gone" { Text(spans: [["text": "other", "spoiler": true]]).id("other") } }
        """)
        let spoilers = screen.type.spoilers, root = try XCTUnwrap(screen.runtime.root), text = try XCTUnwrap(screen.element(withId: "text")), other = try XCTUnwrap(screen.element(withId: "other"))
        var changes = 0
        screen.spoilersChanged = { changes += 1 }
        spoilers.reveal(text)
        spoilers.reveal(other)
        XCTAssertFalse(spoilers.cover(outside: root))
        screen.runtime.set("word", .string("news"))
        screen.updateNow()
        XCTAssertEqual(changes, 1)
        XCTAssertFalse(spoilers.reveals(text))
        XCTAssertTrue(spoilers.reveals(other))
        spoilers.time = Spoilers.duration
        screen.runtime.set("word", .string("gone"))
        screen.updateNow()
        XCTAssertEqual(changes, 2)
        XCTAssertFalse(spoilers.reveals(other))
        XCTAssertEqual(spoilers.shown(other, other.textRuns, drawing: true), 1)
        XCTAssertFalse(spoilers.cover(outside: root))
    }

    private func shot(_ source: String, then change: (Screen) -> Void = { _ in }, marks: ((Screen) throws -> [FoundMark])? = nil) throws -> Data {
        let folder = try temporaryFolder()
        let page = folder.appendingPathComponent("page.loom"), image = folder.appendingPathComponent("page.png")
        try Data(source.utf8).write(to: page)
        let options = try Options([page.path, "--size", "200x60", "--scale", "1", "--shot", image.path]), screen = try Screen(options)
        if let marks {
            screen.frame(CGSize(width: 200, height: 60), scale: 1, time: 0)
            screen.painter.mark(try marks(screen))
        }
        change(screen)
        XCTAssertTrue(try Desktop.run(screen, options))
        return try Data(contentsOf: image)
    }

    func testAMarkIsPaintedOverItsTextOnly() throws {
        let rect = CGRect(x: 8, y: 6, width: 40, height: 14), ink = Ink(1, 0, 0, 0.4)
        func page(_ over: String) -> String {
            "ZStack(alignment: .topLeading) { Text(\"one two three\").frame(width: 160, height: 40).margin(leading: 20, top: 10).id(\"text\")  \(over) }.frame(width: 200, height: 60)"
        }
        let plain = try shot(page("")), marked = try shot(page("")) { screen in
            [FoundMark(element: try XCTUnwrap(screen.element(withId: "text")), rects: [rect], ink: ink)]
        }
        XCTAssertNotEqual(marked, plain)
        XCTAssertEqual(marked, try shot(page("Rect().fill(\"#ff000066\").frame(width: 40, height: 14).margin(leading: 28, top: 16)")))
        XCTAssertEqual(try shot(page("")) { _ in [FoundMark(element: nil, rects: [rect], ink: ink)] }, plain)
    }

    func testAnOldMarkIsNotPaintedOverANewText() throws {
        func page(_ word: String) -> String { "state word = \"\(word)\"\nVStack { Text(word).frame(width: 160, height: 40).id(\"text\") }.frame(width: 200, height: 60)" }
        let marked = try shot(page("one"), then: { $0.runtime.set("word", .string("two")) }) { screen in
            [FoundMark(element: try XCTUnwrap(screen.element(withId: "text")), rects: [CGRect(x: 8, y: 6, width: 40, height: 14)], ink: Ink(1, 0, 0, 0.4))]
        }
        XCTAssertEqual(marked, try shot(page("two")))
    }

    func testNewMarksReplaceTheOldOnesInARecordedRow() throws {
        let screen = try screen("ScrollView { List(spacing: 0) { for i in range(0, 4) key i { HStack { Text(\"row \\(i)\").id(\"row_\\(i)\") }.frame(height: 20) } } }")
        let row = try XCTUnwrap(screen.element(withId: "row_1")), ink = Ink(1, 0, 0, 0.4)
        for time in 1...3 { screen.frame(CGSize(width: 400, height: 100), scale: 1, time: Double(time)) }
        func picture(_ time: Double) throws -> Data {
            try paintedData(screen.size) { scale in screen.frame(screen.size, scale: scale, time: time) }
        }
        let plain = try picture(4)
        screen.painter.mark([FoundMark(element: row, rects: [CGRect(x: 0, y: 0, width: 10, height: 10)], ink: ink)])
        XCTAssertNotEqual(try picture(5), plain)
        XCTAssertEqual(screen.painter.found.count, 1)
        screen.painter.mark([])
        XCTAssertTrue(screen.painter.found.isEmpty)
        XCTAssertEqual(try picture(6), plain)
    }

    private func show(_ source: String) throws -> (view: LoomView, screen: Screen, frame: () -> Void) {
        DesktopStage.install()
        let size = CGSize(width: 300, height: 120), window = LoomViewWindow(size: size), stage = try DesktopStage(window, title: "Find"), drew = Desktop.drawsFrames
        Desktop.drawsFrames = true
        addTeardownBlock { withExtendedLifetime(stage) { (LoomView.makeSurface, Desktop.drawsFrames) = (nil, drew) } }
        let view = LoomView(document: try LoomCompiler.compile(source, trust: .app), frame: CGRect(origin: .zero, size: size), trust: .app)
        window.root.addSubview(view)
        let frame = { stage.arrange(in: size, scale: 1, time: 0) }
        frame()
        return (view, try XCTUnwrap(view.surface as? Screen), frame)
    }

    func testThePageItselfFindsAndRevealsItsRows() throws {
        let (view, screen, _) = try show("""
        ScrollView { List(spacing: 0) { for i in range(0, 60) key i {
            VStack(alignment: .leading) { Text("row \\(i) needle").padding(h: 10).id("row_\\(i)") }.frame(height: 30)
        } } }
        """)
        var time = 0.0
        func frame() {
            time += 1
            screen.frame(view.bounds.size, scale: 1, time: time)
        }
        frame()
        var results: [[String: Value]] = []
        let finder = LoomPageFinder(projection: LoomTextFindProjection())
        finder.onResult = { results.append($0) }
        func settle(_ count: Int) {
            for _ in 0 ..< 200 where results.count < count {
                let turn = expectation(description: "turn")
                DispatchQueue.main.async { turn.fulfill() }
                wait(for: [turn], timeout: 1)
                frame()
            }
        }
        finder.find("NEEDLE", in: view)
        settle(2)
        XCTAssertEqual(results.last, ["status": "complete", "count": 60, "kept": .null])
        finder.select(45)
        frame()
        XCTAssertEqual(try XCTUnwrap(view.firstScroll()).scrollOffset.y, 45 * 30 + 15 - 60, accuracy: 12)
        XCTAssertEqual(results.count, 2)
        finder.close()
    }

    func testAPartOfALigatureIsFound() throws {
        let (view, _, _) = try show("VStack(alignment: .leading) { Text(\"office fix\") }")
        let snapshot = view.renderedTextSnapshot()
        XCTAssertEqual(snapshot.matches("i").count, 2)
        XCTAssertEqual(snapshot.matches("ice").count, 1)
    }

    func testAWheelInsideTheBuiltRowsRaisesTheNotice() throws {
        let (view, screen, frame) = try show("ScrollView { VStack(alignment: .leading) { Rect().frame(width: 20, height: 60)  Text(\"needle\").id(\"text\")  Rect().frame(width: 20, height: 400) } }")
        screen.frame(view.frame.size, scale: 1, time: 0)
        frame()
        let snapshot = view.renderedTextSnapshot(), text = try XCTUnwrap(view.element(id: "text")), place = view.surface.shownFrame(of: text).frame.minY
        XCTAssertEqual(snapshot.matches("needle").count, 1)
        frame()
        XCTAssertTrue(view.isCurrent(snapshot))
        XCTAssertTrue(screen.scroll(CGPoint(x: 20, y: 60), dx: 0, dy: -30, precise: false))
        frame()
        XCTAssertFalse(view.isCurrent(snapshot))
        XCTAssertEqual(view.renderedTextSnapshot().matches("needle").count, 1)
        XCTAssertLessThan(view.surface.shownFrame(of: text).frame.minY, place)
    }
}
