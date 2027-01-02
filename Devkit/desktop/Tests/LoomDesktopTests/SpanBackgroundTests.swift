@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class SpanBackgroundTests: XCTestCase {
    private func open(_ body: String) throws -> Screen {
        try Screen(document: LoomCompiler.compile("ZStack(alignment: .topLeading) { \(body) }.font(size: 14).padding(20)"), title: "", size: CGSize(width: 320, height: 160), state: [:])
    }

    private func shot(_ body: String) throws -> (picture: Data, texts: [Typesetter.Placed]) {
        let screen = try open(body)
        let picture = try pictureData(screen, ["--scale", "2"])
        var texts: [Typesetter.Placed] = []
        screen.change(0) { $0.root.forEachDescendant { if $0.kind == .text { texts.append(screen.type.placed($0)) } } }
        return (picture, texts)
    }

    private func assertPicture(_ spans: String, _ plain: String, _ modifiers: String = "", _ line: UInt = #line, boxes: (TextBlock) -> [(CGRect, radius: Double)]) throws {
        let bare = try shot(plain + modifiers)
        let block = try XCTUnwrap(bare.texts.first).block
        let shapes = boxes(block).map { box, radius in
            "Rectangle().fill(.red).cornerRadius(\(radius)).frame(width: \(Double(box.width)), height: \(Double(box.height))).offset(x: \(Double(box.minX)), y: \(Double(box.minY)))"
        }
        let expected = try shot(shapes.joined(separator: "\n") + "\n" + plain + modifiers).picture
        XCTAssertNotEqual(expected, bare.picture, line: line)
        XCTAssertEqual(try shot(spans + modifiers).picture, expected, line: line)
    }

    func testBackgroundsAreDrawnWhereLoomUIDrawsThem() throws {
        try assertPicture("Text { Span(\"accent\").background(.red) }", "Text(\"accent\")") { block in
            [(CGRect(x: 0, y: block.baselines[0] - block.ascent - 1, width: block.widths[0] + 4, height: block.ascent + block.descent + 2), 4)]
        }
        try assertPicture("Text { Span(\"accent\").badge(.red) }", "Text(\"accent\")") { block in
            let height = block.ascent + block.descent + 2
            return [(CGRect(x: 0, y: block.baselines[0] - (block.ascent - block.descent) / 2 - height / 2, width: block.widths[0] + 3, height: height), height / 2)]
        }
        for modifiers in ["", ".lineLimit(1).frame(width: 60)"] {
            try assertPicture("Text { Span(\"Hiking club\").pill(.red) }", "Text(\"Hiking club\")", modifiers) { block in
                let glyphs = (block.ascent + block.descent).rounded(.down), width = block.widths[0].rounded(.up) + 20
                let top = block.baselines[0] - (glyphs - (glyphs * 0.12).rounded(.down) * 2) - 2
                return [(CGRect(x: (block.widths[0] - width) / 2, y: top, width: width, height: glyphs + 5), (glyphs + 5) / 2)]
            }
        }
        try assertPicture("Text(spans: [[\"text\": \"One line\", \"background\": \"red\", \"block\": true]])", "Text(\"One line\")") { block in
            let height = (block.ascent + block.descent).rounded(.down) + 5
            return [(CGRect(x: -5, y: block.baselines[0] - block.ascent.rounded(.down) - 1, width: block.widths[0] + 10, height: height), height / 2)]
        }
    }
}
