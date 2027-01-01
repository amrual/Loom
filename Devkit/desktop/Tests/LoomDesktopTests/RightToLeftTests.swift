@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
@_spi(LoomTools) import LoomUI
import XCTest

final class RightToLeftTests: TypesetterTestCase {
    private func text(_ source: String) throws -> Element {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("VStack(alignment: .leading) { \(source) }"), measurer: type)
        func find(_ e: Element) -> Element? { e.kind == .text ? e : e.children.lazy.compactMap(find).first }
        return try XCTUnwrap(find(session.layout(in: CGSize(width: 400, height: 200))))
    }

    private func shown(_ source: String) throws -> (placed: Typesetter.Placed, pointed: (CGRect) -> PointedText?) {
        let size = CGSize(width: 400, height: 200), screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
        screen.frame(size, scale: 1, time: 0)
        let line = try XCTUnwrap(screen.runtime.root)
        return (screen.type.placed(line), { screen.hostedPage?.text(line, at: CGPoint(x: $0.midX, y: $0.midY)) })
    }

    func testLinksOfAHebrewLineReadFromRightToLeft() throws {
        let (placed, pointed) = try shown("Text(spans: [[\"text\": \"אחד \", \"link\": \"1\"], [\"text\": \"שתיים\", \"size\": 17, \"link\": \"2\"], [\"text\": \" שלוש\", \"link\": \"3\"]])")
        let frames = placed.content.marks.compactMap { mark in placed.rects(mark.start..<mark.end).first.flatMap { pointed($0)?.link?.frame } }
        guard frames.count == 3 else { return XCTFail("\(frames)") }
        XCTAssertGreaterThan(frames[0].minX, frames[1].maxX - 1)
        XCTAssertGreaterThan(frames[1].minX, frames[2].maxX - 1)
    }

    func testAPictureAndASpoilerFollowTheDisplayedWords() throws {
        let (placed, pointed) = try shown(#"Text(spans: [["text": "ראשון ", "link": "open"], ["text": "*", "image": "check"], ["text": " שני", "spoiler": true]])"#)
        let marks = placed.content.marks
        let hidden = try XCTUnwrap(marks.first { $0.spoiler })
        let spoiler = try XCTUnwrap(placed.rects(hidden.start..<hidden.end).first)
        let word = try XCTUnwrap(marks.first { $0.link != nil }), link = try XCTUnwrap(pointed(XCTUnwrap(placed.rects(word.start..<word.end).first))?.link).frame
        let image = try XCTUnwrap(marks.first { $0.image == "check" })
        let picture = try XCTUnwrap(placed.rects(image.start..<image.end).first)
        XCTAssertFalse(picture.isEmpty)
        XCTAssertLessThanOrEqual(spoiler.maxX, picture.minX + 0.01)
        XCTAssertLessThanOrEqual(picture.maxX, link.minX + 2.01)
        XCTAssertEqual(pointed(spoiler)?.isConcealed, true)
        XCTAssertEqual(pointed(link)?.isConcealed, false)
    }

    func testNaturalAlignmentCountsAnyRun() throws {
        let element = try text(#"Text("abc שלום").textAlign(.natural)"#)
        let block = type.block(element, width: 400)
        XCTAssertTrue(block.isRightToLeft(0))
    }

    func testNumbersSignsAndBracketsOfAMessageStandInReadingOrder() {
        let shaper = HostTextShaper(), styles = [400.0, 700].map { shaper.style(Face(family: Palette.system, size: 14, weight: $0)) }
        let expected = [("النتيجة 3-2", "2-3 ةجيتنلا"), ("خصم 50%", "%50 مصخ"), ("السعر 20$ فقط", "طقف $20 رعسلا"), ("12:30-14:00 مساء", "ءاسم 12:30-14:00"),
                        ("שלום, John (Smith)!", "!John (Smith) ,םולש"), ("abc (שלום) 12", "abc (םולש) 12"), ("\u{200F}iPhone 15!", "!iPhone 15\u{200F}"), ("price 20$", "price 20$")]
        XCTAssertEqual(shaper.readingParts(of: "א\0\u{301}\nb").last?.end, 5)
        for (text, shown) in expected {
            let source = text as NSString
            for cut in 0..<source.length {
                let runs = [LoomClusterText.Run(source.substring(to: cut), style: styles[0]), .init(source.substring(from: cut), style: styles[1])]
                let line = LoomClusterText(runs, shaper: shaper).breaker().rest(at: 0)
                let letters = line.glyphs.map { $0.isRightToLeft ? String(source.substring(with: $0.range).reversed()) : source.substring(with: $0.range) }
                XCTAssertEqual(letters.joined(), shown, "\(cut)")
            }
        }
    }

    func testAMessageIsDrawnLikeTheSameWordsOnAnyScreen() throws {
        DesktopStage.install()
        addTeardownBlock { LoomView.makeSurface = nil }
        func picture(_ spans: String, _ text: String? = nil) throws -> Data {
            let source = "VStack(alignment: .leading) { Text(\(spans)).font(size: 20) }.padding(10)"
            let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: CGSize(width: 640, height: 50), state: [:])
            if let text {
                let layout = try XCTUnwrap(LoomCoreTextBackend.Label(text, font: .systemFont(ofSize: 20)).layout(width: 620)).withFixedColors()
                let hosted = HostedText(layout, generation: 1, palette: screen.painter.palette)
                screen.type.hostedText = { _ in hosted }
            }
            return try pictureData(screen, ["--scale", "2"])
        }
        var texts = ["النتيجة 3-2", "خصم (50%)", "שלום (John)!", "שלום (12) [3]?!", "abc (שלום) 12", "Hello, John (Smith)!", "خصم (٥٠٪)", "الأسعار 50%، 20%، 10%", "في (2024)، (2025)"]
        #if os(Linux)
        let parts = "خصم مُحَمَّد שלום קָפֶה John cafe\u{301} 50% ٥٠٪ $20 ٢٠ 3-2 ١٢:٣٠ (50%) (٢٠) [John] @durov".components(separatedBy: " "), signs = ["", "", "", "،", ",", ".", "!", "؟", "٪", " -", ":"]
        func word(_ seed: Int, _ place: Int) -> String { parts[seed * (place * 7 + 3) % parts.count] + signs[seed * (place + 5) % signs.count] }
        for seed in 1...100 { texts.append((0...seed % 5).map { word(seed, $0) }.joined(separator: " ")) }
        #endif
        for text in texts {
            XCTAssertEqual(try picture("spans: [[\"text\": \"\(text)\"]]", text), try picture("\"\(text)\""), text)
        }
    }

    func testALetterAddedToAMessageTurnsTheSignBeforeIt() {
        let shaper = HostTextShaper(), styles = [400.0, 700].map { shaper.style(Face(family: Palette.system, size: 14, weight: $0)) }
        func order(_ added: String) -> [Int] {
            LoomClusterText(zip(["ab אב!", added], styles).map { .init($0, style: $1) }, shaper: shaper).breaker().rest(at: 0).glyphs.map(\.range.location)
        }
        XCTAssertEqual(order(" "), [0, 1, 2, 4, 3, 5, 6])
        XCTAssertEqual(order(" ג"), [0, 1, 2, 7, 6, 5, 4, 3])
        XCTAssertEqual(order(" c"), [0, 1, 2, 4, 3, 5, 6, 7])
    }

    func testASelectionAcrossBothDirectionsHasSeparateBoxes() throws {
        let block = type.block(try text("Text(\"one שלום two\")"), width: 400)
        let from = "one ".utf8.count + 4, to = "one שלום tw".utf8.count
        XCTAssertEqual(block.rects(from, to).count, 2)
        XCTAssertEqual(type.block(try text("Text(\"one two\")"), width: 400).rects(1, 5).count, 1)
    }
}
