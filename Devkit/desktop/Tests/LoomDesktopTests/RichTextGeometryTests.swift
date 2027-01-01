@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class RichTextGeometryTests: TypesetterTestCase {
    private let size = CGSize(width: 400, height: 240)

    private func text(_ source: String) throws -> Element {
        let session = LoomLayoutSession(document: try LoomCompiler.compile("VStack { \(source) }"), measurer: type)
        let root = session.layout(in: size)
        var label: Element?
        root.forEachDescendant { if $0.kind == .text { label = $0 } }
        return try XCTUnwrap(label)
    }

    private func shown(_ source: String, _ state: [String: Value] = [:]) throws -> (screen: Screen, label: Element, placed: Typesetter.Placed) {
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: state)
        screen.frame(size, scale: 1, time: 0)
        let label = try XCTUnwrap(screen.runtime.root.kind == .text ? screen.runtime.root : screen.runtime.root.children.first { $0.kind == .text })
        return (screen, label, screen.type.placed(label))
    }

    func testSpoilerUsesTheLineBoxUntilItsLinkIsRevealed() throws {
        let source = #"Text(spans: [["text": "Public\n"], ["text": "Secret", "link": "open", "spoiler": true]]).font(size: 13).lineHeight(points: 40).textAlign(.center).frame(width: 240)"#
        let (screen, label, placed) = try shown(source)
        guard placed.block.lines == 2 else { return XCTFail("Expected two lines") }
        let baseline = placed.origin.y + CGFloat(placed.block.baselines[1]), word = try XCTUnwrap(placed.rects(7..<13).first)
        func pointed(_ y: CGFloat) throws -> PointedText { try XCTUnwrap(screen.hostedPage?.text(label, at: CGPoint(x: word.midX, y: y))) }
        XCTAssertTrue(try pointed(baseline - 35).isConcealed)
        XCTAssertFalse(try pointed(baseline - 39).isConcealed)
        var time = 1.0
        screen.clock.uptime = { time }
        screen.click(screen.window(label).bounds(word).origin)
        screen.frame(size, scale: 1, time: time)
        time += Spoilers.duration
        screen.frame(size, scale: 1, time: time)
        let above = try pointed(baseline - 35), link = try XCTUnwrap(pointed(word.midY).link)
        XCTAssertFalse(above.isConcealed)
        XCTAssertNil(above.link)
        XCTAssertEqual(link.target, "open")
        XCTAssertFalse(link.frame.contains(CGPoint(x: word.midX, y: baseline - 35)))
    }

    func testSpoilerExcludesLineSpacingAndUsesEachLinesDescent() throws {
        let (screen, label, placed) = try shown(#"Text(spans: [["text": "First\n", "spoiler": true], ["text": "Second", "spoiler": true, "size": 24]]).font(size: 16)"#)
        let block = placed.block, height = CGFloat((block.ascent + block.descent).rounded(.down))
        guard block.lines == 2 else { return XCTFail("Expected two lines") }
        let covers = zip(block.baselines, block.lineMetrics).map { baseline, metrics in
            let top = placed.origin.y + CGFloat(baseline) - height + 2
            return top...top + height + ceil(metrics.descent - metrics.leading)
        }
        for edge in covers.flatMap({ [$0.lowerBound, $0.upperBound] }) {
            for y in [edge - 0.1, edge + 0.1] {
                let pointed = try XCTUnwrap(screen.hostedPage?.text(label, at: CGPoint(x: placed.origin.x + 5, y: y)))
                XCTAssertEqual(pointed.isConcealed, covers.contains { $0.contains(y) }, "\(y) \(covers)")
            }
        }
    }

    func testLinksFollowTheFontsOnTheirOwnLines() throws {
        for (title, note) in [("Title", "Note"), ("כותרת", "הערה"), ("Title שלום", "Note שלום")] {
            let (screen, label, placed) = try shown("""
            Text(spans: [["text": "\(title)\\n", "size": 32, "link": "large"], ["text": "\(note)", "size": 10, "link": "small"]])
                .font(size: 18).lineHeight(points: 56).padding(6).textAlign(.center).frame(width: 240)
            """)
            let block = placed.block, links = placed.content.marks
            guard links.count == 2, block.lines == 2 else { return XCTFail("Expected two linked lines") }
            XCTAssertGreaterThan(block.lineMetrics[0].ascent, block.lineMetrics[1].ascent)
            for (line, link) in links.enumerated() {
                let letters = try XCTUnwrap(placed.rects(link.start..<link.end).first)
                func pointed(_ y: CGFloat) -> (target: String, header: String?, range: Range<Int>?, frame: CGRect)? { screen.hostedPage?.text(label, at: CGPoint(x: letters.midX, y: y))?.link }
                let metrics = block.lineMetrics[line], baseline = placed.origin.y + CGFloat(block.baselines[line])
                let edges = (baseline - metrics.ascent - 1, baseline + metrics.descent + 1)
                XCTAssertEqual([edges.0 + 0.1, edges.1 - 0.1].map { pointed($0)?.target }, [link.link, link.link])
                XCTAssertNil(pointed(edges.0 - 0.1))
                let frame = try XCTUnwrap(pointed(baseline - 1)).frame
                XCTAssertEqual(frame.minY, letters.minY, accuracy: 0.001)
                XCTAssertEqual(frame.maxY, letters.maxY, accuracy: 0.001)
                XCTAssertEqual(letters.minY, baseline - CGFloat(block.ascent), accuracy: 0.001)
                XCTAssertEqual(letters.height, CGFloat(block.ascent + block.descent), accuracy: 0.001)
            }
        }
    }

    func testThousandsOfLinksAreFoundQuickly() throws {
        let source = Value.string(String(repeating: "[a](https://a.b)\n", count: 20_000)), lines = [0, 9_999, 19_999]
        let (screen, label, placed) = try shown("state source = \"\"\nVStack { Text(source).markdown(.rich) }", ["source": source])
        let marks = placed.content.marks
        XCTAssertEqual(marks.count, 20_000)
        let points = lines.map { CGPoint(x: placed.origin.x + 2, y: placed.origin.y + CGFloat(placed.block.baselines[$0]) - 2) }
        let begun = ContinuousClock.now
        let rects = marks.flatMap { placed.rects($0.start..<$0.end) }, links = points.map { screen.hostedPage?.text(label, at: $0)?.link }
        XCTAssertLessThan(ContinuousClock.now - begun, .seconds(1))
        XCTAssertEqual(links.map { $0?.range }, lines.map { $0 * 2..<$0 * 2 + 1 })
        XCTAssertEqual(rects.count, 20_000)
        XCTAssertEqual(rects.map(\.minY), rects.map(\.minY).sorted())
        for line in stride(from: 0, to: rects.count, by: 97) {
            let frame = rects[line], link = try XCTUnwrap(screen.hostedPage?.text(label, at: CGPoint(x: frame.midX, y: frame.midY))?.link)
            XCTAssertEqual(link.range, line * 2..<line * 2 + 1)
            XCTAssertEqual(link.frame.minY, frame.minY, accuracy: 0.01)
        }
    }

    func testALetterWiderThanItsLineStillAlignsInsideTheBox() throws {
        let label = try text(#"Text("W").font(size: 36).firstLineIndent(2)"#)
        let block = type.block(label, width: 8)
        let width = try XCTUnwrap(block.widths.first)
        XCTAssertGreaterThan(width, 8)
        XCTAssertEqual(block.lead(0, width: 8, align: .start), 2)
        XCTAssertEqual(block.lead(0, width: 8, align: .center) + width / 2, 5, accuracy: 0.001)
        XCTAssertEqual(block.lead(0, width: 8, align: .end) + width, 8, accuracy: 0.001)
    }

    func testNaturalAlignmentKeepsTheRightEdgeOfAWideHebrewLetter() throws {
        let label = try text(#"Text("ש").font(size: 36).textAlign(.natural)"#)
        let block = type.block(label, width: 6)
        let width = try XCTUnwrap(block.widths.first)
        XCTAssertGreaterThan(width, 6)
        XCTAssertEqual(block.lead(0, width: 6, align: .start) + width, 6, accuracy: 0.001)
        let editing = type.block(.init(spans: type.content(label).spans, width: 6, editing: true))
        XCTAssertEqual(editing.lead(0, width: 6, align: .start), 0)
    }

    func testSmoothCenterKeepsHalfPointsWithoutChangingLineBreaks() throws {
        for source in [#"Text("Title\nSubtitle")"#, #"Text(spans: [["text": "Code", "quote": ["id": "q", "header": "Title", "link": "copy"]]])"#] {
            let label = source + ".textAlign(.center)"
            let plain = type.block(try text(label), width: 300)
            let smooth = type.block(try text(label + ".smoothFonts()"), width: 300)
            XCTAssertTrue(plain.layout === smooth.layout)
            let width = Double(plain.size.width) + 31
            for line in 0..<plain.lines {
                let at = plain.lead(line, width: width, align: .center)
                XCTAssertEqual(smooth.lead(line, width: width, align: .center), at - 0.5, accuracy: 0.001)
                XCTAssertEqual(smooth.lead(line, width: width, align: .end), plain.lead(line, width: width, align: .end))
            }
            if !plain.quotes.isEmpty {
                XCTAssertEqual(smooth.shift(width: width, align: .center), 15.5)
                XCTAssertEqual(plain.shift(width: width, align: .center), 16)
            }
        }
    }
}
