@testable import LoomDesktop
@testable import LoomRenderer
import LoomCore
import XCTest

final class TextSelectionTests: DesktopTextTestCase {
    func testADoubleClickSelectsTheWordUnderThePointerInBothDirections() throws {
        func selectable(_ text: String) throws -> Screen {
            try open("Text(\"\(text)\").selectable().frame(width: 400, height: 100)", size: CGSize(width: 400, height: 100))
        }
        for words in [["one", "two", "three"], ["שלום", "עולם", "טוב"], ["שלום", "abc", "עולם"], ["one", "שלום", "two"]] {
            let screen = try selectable(words.joined(separator: " "))
            let placed = screen.type.placed(screen.runtime.root)
            var byte = 0
            for word in words {
                for letter in word {
                    let rect = try XCTUnwrap(placed.rects(byte..<byte + letter.utf8.count).first)
                    byte += letter.utf8.count
                    for part in [0.1, 0.4, 0.6, 0.9] {
                        let p = CGPoint(x: rect.minX + rect.width * part, y: rect.midY)
                        screen.click(p, clicks: 2)
                        XCTAssertEqual(screen.selectedText, word, "\(letter) at \(part)")
                    }
                }
                byte += 1
            }
        }
        for (line, away) in [("one two", 40.0), ("שלום עולם", -40.0)] {
            let screen = try selectable(line + "\\nthree")
            let placed = screen.type.placed(screen.runtime.root), whole = try XCTUnwrap(placed.rects(0..<line.utf8.count).first)
            let start = CGPoint(x: away > 0 ? whole.minX + 4 : whole.maxX - 4, y: whole.midY), end = CGPoint(x: (away > 0 ? whole.maxX : whole.minX) + away, y: whole.midY)
            screen.down(start, button: 0, clicks: 2, modifiers: 0)
            screen.move(end, held: true)
            XCTAssertEqual(screen.selectedText, line)
            screen.up(end, button: 0, clicks: 2, modifiers: 0)
        }
    }

    func testAShiftPressNeverLosesTheSelection() throws {
        let size = CGSize(width: 300, height: 160)
        let screen = try open("""
        VStack(alignment: .leading, spacing: 0) {
            Text("one two three\\nfour").selectable().id("first").frame(height: 60)
            Text("a rather long second line").selectable().id("second").frame(height: 40)
            Rect().frame(width: 300, height: 60).onTap { emit("tap") }
        }.frame(width: 300, height: 160, alignment: .topLeading)
        """, size: size)
        func press(_ p: CGPoint, clicks: Int = 1, modifiers: UInt32 = 0) {
            screen.click(p, clicks: clicks, modifiers: modifiers)
            screen.frame(size, scale: 1, time: 0)
        }
        func place(_ id: String, _ range: Range<Int>) throws -> CGRect {
            let e = try element(screen, id)
            return screen.window(e).bounds(try XCTUnwrap(screen.type.placed(e).rects(range).first))
        }
        let word = try place("first", 0..<3), later = try place("first", 8..<13), short = try place("first", 14..<18), other = try place("second", 0..<25)
        func select() {
            press(CGPoint(x: word.midX, y: word.midY), clicks: 2)
            XCTAssertEqual(screen.selectedText, "one")
        }
        for clear in [CGPoint(x: other.maxX - 2, y: other.midY), CGPoint(x: 290, y: 150), CGPoint(x: short.maxX + 6, y: short.midY)] {
            select()
            press(clear, modifiers: 1)
            XCTAssertEqual(screen.selectedText, "one", "\(clear)")
        }
        XCTAssertEqual(events, ["tap"])
        select()
        press(CGPoint(x: later.maxX - 1, y: later.midY), modifiers: 1)
        XCTAssertEqual(screen.selectedText, "one two three")
        press(CGPoint(x: other.midX, y: other.midY))
        XCTAssertNil(screen.selectedText)
        for (clicks, taken) in [(2, "one"), (3, "one two three"), (4, "one"), (5, "one")] {
            press(CGPoint(x: word.midX, y: word.midY), clicks: clicks)
            XCTAssertEqual(screen.selectedText, taken, "\(clicks)")
        }
    }

    private func renderSelection(_ source: String, size: String, selection: String, colors: String, active: Bool = true, dark: Bool = false) throws -> (Screen, Data) {
        let folder = try temporaryFolder()
        let theme = folder.appendingPathComponent("theme.json"), page = folder.appendingPathComponent("page.loom"), image = folder.appendingPathComponent("page.png")
        try Data("{\"Mine\": {\"isDark\": \(dark), \"fonts\": {}, \"colors\": {\(colors)}}}".utf8).write(to: theme)
        try Data(source.utf8).write(to: page)
        let options = try Options([page.path, "--theme", theme.path + ":Mine", "--size", size, "--scale", "1", "--select", selection, "--shot", image.path])
        let screen = try Screen(options)
        if !active { screen.painter.keyWindow = { false } }
        XCTAssertTrue(try runLed(screen, options))
        return (screen, try Data(contentsOf: image))
    }

    func testTheSelectionTakesTheColourOfTheThemeAndTurnsGreyInAnInactiveWindow() throws {
        func shot(_ colors: String, active: Bool = true, dark: Bool = false) throws -> Data {
            let (screen, image) = try renderSelection(#"Text("one two three").selectable().frame(width: 200, height: 40)"#, size: "200x40", selection: "10,20,10,20,2", colors: colors, active: active, dark: dark)
            XCTAssertEqual(screen.selectedText, "one")
            return image
        }
        let accent = "\"accent\": \"#0000ff\""
        for dark in [false, true] {
            XCTAssertEqual(try shot(accent, dark: dark), try shot(accent + ", \"selection\": \"#0000ff4d\"", dark: dark))
            XCTAssertEqual(try shot(accent + ", \"selection\": \"#ff0000\"", dark: dark), try shot("\"accent\": \"#00ff00\", \"selection\": \"#ff0000\"", dark: dark))
            for colors in [accent, accent + ", \"selection\": \"#ff0000\""] {
                XCTAssertEqual(try shot(colors, active: false, dark: dark), try shot("\"selection\": \"#aaaaaa\"", dark: dark))
            }
        }
    }

    func testSelectionShapeStepsCoverAllLineLayouts() {
        let single = LoomSelectionShapeModel.steps([CGRect(x: 10, y: 10, width: 80, height: 20)], radius: 5)
        XCTAssertEqual(single.filter { if case .curve = $0 { return true }; return false }.count, 4)

        let multi = LoomSelectionShapeModel.steps([
            CGRect(x: 10, y: 10, width: 120, height: 20),
            CGRect(x: 10, y: 34, width: 60, height: 20),
        ], radius: 5)
        XCTAssertEqual(multi.filter { if case .close = $0 { return true }; return false }.count, 1)
        XCTAssertEqual(multi.filter { if case .curve = $0 { return true }; return false }.count, 6)

        let apart = LoomSelectionShapeModel.steps([
            CGRect(x: 10, y: 10, width: 80, height: 20),
            CGRect(x: 10, y: 60, width: 80, height: 20),
        ], radius: 5)
        XCTAssertEqual(apart.filter { if case .close = $0 { return true }; return false }.count, 2)

        let rtl = LoomSelectionShapeModel.steps([
            CGRect(x: 40, y: 10, width: 100, height: 20),
            CGRect(x: 80, y: 34, width: 60, height: 20),
        ], radius: 5)
        XCTAssertEqual(rtl.filter { if case .close = $0 { return true }; return false }.count, 1)
    }

    func testMultiLineSelectedTextFillsOneRoundedShapeAcrossLineGap() throws {
        let source = ##"Text("First line of text\nSecond").fontSize(20).lineHeight(1.6).selectable().frame(width: 240, height: 80).background("#ffffff")"##
        let (screen, image) = try renderSelection(source, size: "240x80", selection: "4,16,100,60,1", colors: ##""text": "#000000", "selection": "#ff0000""##)
        let rects = screen.type.placed(screen.runtime.root).rects(try XCTUnwrap(screen.painter.selection).range)
        guard rects.count == 2 else { return XCTFail("expected 2 selection rects, got \(rects.count): \(rects), text=\(screen.selectedText ?? "nil")") }
        XCTAssertGreaterThan(rects[1].minY - rects[0].maxY, 2)
        let decoded = try XCTUnwrap(TestPNG.decode(image))
        let gapY = Int(((rects[0].maxY + rects[1].minY) / 2).rounded())
        let gapX = Int((rects[0].minX + 10).rounded())
        let gap = decoded.rgb(gapX, gapY)
        XCTAssertGreaterThan(gap.r, 200)
        XCTAssertLessThan(gap.g, 40)
        XCTAssertLessThan(gap.b, 40)
        let isRed = { (x: Int, y: Int) in decoded.rgb(x, y).r > 200 && decoded.rgb(x, y).g < 40 }
        let left = try XCTUnwrap((0..<240).first { x in (0..<80).contains { isRed(x, $0) } }), top = try XCTUnwrap((0..<80).first { y in (0..<240).contains { isRed($0, y) } })
        let corner = decoded.rgb(left, top)
        XCTAssertGreaterThan(corner.g, 200)
        XCTAssertGreaterThan(corner.b, 200)
    }

    func testASelectedBlankLineJoinsTheLinesAroundIt() throws {
        let source = ##"Text("some words here\n\nand more").font(size: 16).selectable().frame(width: 240, height: 80).background("#ffffff")"##
        let (screen, image) = try renderSelection(source, size: "240x80", selection: "1,10,200,70,1", colors: ##""selection": "#ff0000""##)
        XCTAssertEqual(screen.selectedText, "some words here\n\nand more")
        let rects = screen.type.placed(screen.runtime.root).rects(0..<25), first = try XCTUnwrap(rects.first), last = try XCTUnwrap(rects.last)
        let band = try XCTUnwrap(TestPNG.decode(image)).rgb(Int(first.minX.rounded()), Int((first.maxY + last.minY) / 2))
        XCTAssertEqual([band.r, band.g, band.b], [255, 0, 0])
    }

    #if os(Linux)
    func testASelectionKeepsTheHeightThatThePageDraws() throws {
        for (style, height) in [("fontSize(13)", 20), ("fontSize(14)", 20), ("fontSize(16)", 23), ("fontSize(28)", 40), ("fontSize(14).lineHeight(points: 30)", 34)] {
            let source = ##"Text("some").\##(style).selectable().frame(width: 120, height: 80).background("#ffffff")"##
            let (screen, image) = try renderSelection(source, size: "120x80", selection: "10,40,10,40,2", colors: ##""text": "#ff0000", "selection": "#ff0000""##)
            XCTAssertEqual(screen.selectedText, "some", style)
            let decoded = try XCTUnwrap(TestPNG.decode(image))
            XCTAssertEqual(Double((0..<80).filter { decoded.rgb(10, $0).g < 128 }.count), Double(height), accuracy: 1, style)
        }
    }
    #endif
}
