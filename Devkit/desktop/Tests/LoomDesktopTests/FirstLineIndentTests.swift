@testable import LoomDesktop
@testable import LoomRenderer
import LoomCore
import XCTest

final class FirstLineIndentTests: DesktopTextTestCase {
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
}
