@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class FirstLineIndentTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 220, height: 120) }
    private static let rich = """
    [["image": "photo", "text": "*"], ["text": " "], ["text": "link", "link": "open"], ["text": " "], ["text": "secret", "spoiler": true], ["text": " "],
     ["text": "mark", "background": "#ffee00"], ["text": "\\nsecond "], ["text": "line", "link": "below"]]
    """

    private func screen(_ text: String, rightToLeft: Bool = true) throws -> Screen {
        try open("VStack(alignment: .leading) { \(text).font(size: 13).id(\"text\") }.onLink { emit(\"open\", url) }", rightToLeft: rightToLeft)
    }

    private func placed(_ screen: Screen) throws -> Typesetter.Placed { screen.type.placed(try XCTUnwrap(screen.element(withId: "text"))) }

    private func lines(_ modifiers: String, rightToLeft: Bool = true) throws -> [(left: Double, right: Double, bytes: Range<Int>)] {
        let placed = try placed(screen("Text(\"one two three four five six seven eight nine\")\(modifiers).firstLineIndent(39).frame(width: 220)", rightToLeft: rightToLeft)), block = placed.block
        return (0..<block.lines).map { line in
            let left = block.lead(line, width: placed.width, align: placed.align)
            return (left, left + block.widths[line], block.start(line)..<block.end(line))
        }
    }

    func testTheIndentIsOnTheSideWhereAParagraphStarts() throws {
        let left = try lines("", rightToLeft: false), right = try lines("")
        XCTAssertEqual(right.count, 2)
        XCTAssertEqual(right[0].right, 220 - 39, accuracy: 1)
        XCTAssertEqual(right[1].right, 220, accuracy: 1)
        XCTAssertEqual(right.map(\.bytes), left.map(\.bytes))
        let limited = try lines(".lineLimit(1)")
        XCTAssertEqual(limited[0].right, 220 - 39, accuracy: 1)
        let short = try placed(screen("Text(\"one\").firstLineIndent(39).frame(width: 220)")), block = short.block
        XCTAssertEqual(block.lead(0, width: 220, align: short.align) + block.widths[0], 220 - 39, accuracy: 1)
    }

    func testEveryAlignmentIsTheMirrorOfTheOtherDirection() throws {
        for align in ["leading", "center", "trailing"] {
            let left = try lines(".textAlign(.\(align))", rightToLeft: false), right = try lines(".textAlign(.\(align))")
            XCTAssertEqual(left.count, right.count)
            for (a, b) in zip(left, right) {
                XCTAssertEqual(a.bytes, b.bytes)
                XCTAssertEqual(b.right, 220 - a.left, accuracy: 1, align)
                XCTAssertEqual(b.left, 220 - a.right, accuracy: 1, align)
            }
        }
    }

    func testLeftToRightTextKeepsItsIndentOnTheLeft() throws {
        XCTAssertEqual(try lines("", rightToLeft: false).map(\.left), [39, 0])
        XCTAssertEqual(try lines(".layoutDirection(.leftToRight)").map(\.left), [39, 0])
        XCTAssertEqual(try lines(".textAlign(.natural)").map(\.left), [39, 0])
        for line in try lines(".textAlign(.trailing)", rightToLeft: false) { XCTAssertEqual(line.right, 220, accuracy: 1) }
    }

    private struct Parts {
        var pictures: [CGRect] = []
        var backgrounds: [CGRect] = []
        var links: [CGRect] = []
        var marks: [[CGRect]] = []
        var selection: [CGRect] = []
        var letters: [CGRect] = []
    }

    private func parts(_ modifiers: String) throws -> Parts {
        let screen = try screen("Text(spans: \(Self.rich)).selectable()\(modifiers).frame(width: 220)")
        let placed = try placed(screen), label = try XCTUnwrap(screen.element(withId: "text"))
        var parts = Parts()
        parts.pictures = placed.content.marks.filter { $0.image != nil }.flatMap { placed.rects($0.start..<$0.end) }
        parts.backgrounds = placed.backgrounds.flatMap { background -> [CGRect] in
            switch background.figure {
            case let .rounded(rect, _), let .pill(rect): return [rect]
            case let .block(rects): return rects
            }
        }
        parts.marks = placed.content.marks.map { placed.rects($0.start..<$0.end) }
        let centers = zip(placed.content.marks, parts.marks).compactMap { mark, rects in mark.link == nil ? nil : rects.first.map { CGPoint(x: $0.midX, y: $0.midY) } }
        parts.links = centers.compactMap { screen.hostedPage?.text(label, at: $0)?.link?.frame }
        parts.selection = placed.rects(0..<placed.string.utf8.count)
        parts.letters = placed.glyphs(revealed: true).map(\.rect)
        return parts
    }

    func testPicturesLinksSpoilersHighlightsSelectionAndSearchMarksMoveWithTheFirstLine() throws {
        let plain = try parts(""), indented = try parts(".firstLineIndent(39)")
        let second = try XCTUnwrap(plain.letters.last).minY - 4
        func moved(_ rects: [CGRect]) -> [CGRect] { rects.map { $0.midY < second ? $0.offsetBy(dx: -39, dy: 0) : $0 } }
        func check(_ actual: [CGRect], _ before: [CGRect], _ name: String) {
            XCTAssertEqual(actual.count, before.count, name)
            for (a, b) in zip(actual, moved(before)) {
                XCTAssertEqual(a.minX, b.minX, accuracy: 0.01, name)
                XCTAssertEqual(a.width, b.width, accuracy: 0.01, name)
                XCTAssertEqual(a.minY, b.minY, accuracy: 0.01, name)
            }
        }
        XCTAssertEqual(plain.pictures.count, 1)
        XCTAssertEqual(plain.backgrounds.count, 1)
        XCTAssertEqual(plain.links.count, 2)
        XCTAssertEqual(plain.selection.count, 2)
        check(indented.pictures, plain.pictures, "picture")
        check(indented.backgrounds, plain.backgrounds, "highlight")
        check(indented.links, plain.links, "links")
        check(indented.marks.flatMap { $0 }, plain.marks.flatMap { $0 }, "marks")
        check(indented.selection, plain.selection, "selection")
        check(indented.letters, plain.letters, "letters")
    }

    func testAClickAndADoubleClickMeetTheWordsWhereTheyAreDrawn() throws {
        let screen = try screen("Text(spans: [[\"text\": \"one\", \"link\": \"open\"], [\"text\": \" two\\nthree\"]]).selectable().firstLineIndent(39).frame(width: 220)")
        let label = try XCTUnwrap(screen.element(withId: "text")), text = try placed(screen)
        let right = label.layerFrame.maxX - 39
        var opened: [String] = []
        screen.emitted = { opened.append(([$0] + $1.map(\.text)).joined(separator: " ")); return true }
        func press(_ x: CGFloat, clicks: Int) {
            let point = CGPoint(x: x, y: label.layerFrame.minY + 8)
            screen.click(point, clicks: clicks)
        }
        press(right - 4, clicks: 2)
        XCTAssertEqual(screen.selectedText, "two")
        press(right - CGFloat(text.block.widths[0]) + 4, clicks: 1)
        XCTAssertEqual(opened, ["open open"])
    }

    func testPageBreaksJoinedWordsAndEmojiAtTheWidthsOfTheirLines() throws {
        let source = """
        VStack(alignment: .leading) {
            Text("لايستطيعالإنسانأنيعيشبلاهواء ولا ماء").id("joined")
            Text("السلام عليكم ورحمة الله وبركاته").lineBreak(.balance).id("balanced")
            Text("🙂\\n🙂🙂\\n").id("emoji")
            Text("").kerning(0.5).id("empty")
            Text("مرحبا\\tبكم في بيتنا").firstLineIndent(9).id("tab")
            Text("أهلا\\tبكم في المنزل").kerning(0.5).id("kerned")
            Text("a\u{a0}b\u{200b}c").lineBreak(.balance).id("spaces")
            Text("\u{a0}").id("blank")
        }
        """
        for room: CGFloat in [9, 10, 15, 16, 23, 28, 34, 42, 65, 115] {
            let screen = try open(source, size: CGSize(width: room, height: 2000))
            for name in ["joined", "balanced", "emoji", "empty", "tab", "kerned", "spaces", "blank"] {
                let label = try XCTUnwrap(screen.element(withId: name))
                let block = screen.type.block(label, width: room)
                XCTAssertEqual(label.frame.size, block.size, "\(name) at \(room)")
            }
        }
    }

    func testFirstBaselineUsesTheFirstLineInsideTheQuote() throws {
        let screen = try open("""
        HStack(alignment: .firstBaseline) {
            Text("A").font(size: 34).id("letter")
            Text(spans: [["text": "quoted", "quote": ["id": "q", "space": 4, "header": "Swift", "code": true]]]).id("quote")
        }
        """)
        func baseline(_ name: String) throws -> Double {
            let label = try XCTUnwrap(screen.element(withId: name))
            return label.frame.minY + (try XCTUnwrap(screen.type.placed(label).block.baselines.first))
        }
        XCTAssertEqual(try baseline("letter"), try baseline("quote"), accuracy: 0.5)
    }

    func testAStreamedTextUncoversFromItsDrawnEdge() throws {
        for rightToLeft in [false, true] {
            let stage = try PaintStage("""
                state word = "one"
                Text(word).color("#000000").textAlign(.trailing).firstLineIndent(39).frame(width: 220).contentTransition("stream")
                """, CGSize(width: 220, height: 40), paper: Ink(1, 1, 1))
            stage.session.engine.rightToLeft = rightToLeft
            func inkWidth(_ time: Double) throws -> Double {
                let image = try XCTUnwrap(TestPNG.decode(stage.shot(time)))
                let columns = (0..<image.width).filter { x in
                    (0..<image.height).contains { y in image.rgb(x, y).r < 128 }
                }
                return Double(try XCTUnwrap(columns.last) - XCTUnwrap(columns.first) + 1)
            }
            let before = try inkWidth(0)
            stage.set("word", .string("one two"))
            XCTAssertEqual(try inkWidth(1), before, accuracy: 3, "\(rightToLeft)")
            XCTAssertGreaterThan(try inkWidth(2), before + 3, "\(rightToLeft)")
        }
    }

    func testAnIndentedTextKeepsItsLinesAtItsOwnWidthInBothDirections() throws {
        let words = "Text(\"one two three four, https://example.com/a-long-link five six seven\").firstLineIndent(39)"
        let left = try screen(words, rightToLeft: false), right = try screen(words)
        let (a, b) = (try XCTUnwrap(left.element(withId: "text")), try XCTUnwrap(right.element(withId: "text")))
        func lines(_ block: TextBlock) -> [Range<Int>] { (0..<block.lines).map { block.start($0)..<block.end($0) } }
        for width in stride(from: CGFloat(60), through: 420, by: 3) {
            let known = left.type.block(a, width: width), turned = right.type.block(b, width: width)
            XCTAssertEqual(turned.size, known.size, "\(width)")
            XCTAssertEqual(lines(turned), lines(known), "\(width)")
            XCTAssertEqual(lines(right.type.block(b, width: turned.size.width)), lines(turned), "\(width)")
        }
    }

    func testATurnedInterfaceMovesTheIndentOfAKnownText() throws {
        let type = try Typesetter(palette: Palette(file: nil, name: "light"), images: Images(icons: nil, media: nil))
        let session = LoomLayoutSession(document: try LoomCompiler.compile("VStack { Text(\"one\").firstLineIndent(39).frame(width: 220) }"), measurer: type)
        func right(_ rightToLeft: Bool) throws -> Double {
            session.engine.rightToLeft = rightToLeft
            session.runtime.root.invalidateSubtreeLayout()
            let placed = type.placed(try XCTUnwrap(session.layout(in: size).children.first))
            return placed.block.lead(0, width: placed.width, align: placed.align) + placed.block.widths[0]
        }
        let left = try right(false)
        XCTAssertEqual(try right(true), 220 - 39, accuracy: 1)
        XCTAssertEqual(try right(false), left, accuracy: 0.01)
    }
}
