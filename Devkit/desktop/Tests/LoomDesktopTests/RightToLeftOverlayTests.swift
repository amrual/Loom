@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class RightToLeftOverlayTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 420, height: 300) }

    private func menu(at p: CGPoint, _ source: String = "ZStack { TextField(\"Name\").fillWidth().frame(height: 280) }.fillWidth()", rightToLeft: Bool) throws -> PageMenu {
        let screen = try open(source, rightToLeft: rightToLeft)
        screen.click(p, button: 1)
        return try XCTUnwrap(screen.openMenu)
    }

    func testTheCopyMenuOfATextOpensToTheSameSide() throws {
        let source = "VStack { Text(\"" + Array(repeating: "words", count: 10).joined(separator: " ") + "\").selectable().id(\"text\") }"
        for rightToLeft in [false, true] {
            let screen = try open(source, rightToLeft: rightToLeft), text = try XCTUnwrap(screen.element(withId: "text"))
            let rect = try XCTUnwrap(screen.type.placed(text).rects(30 ..< 35).first)
            let p = screen.window(text).apply(CGPoint(x: rect.midX, y: rect.midY))
            screen.click(p, clicks: 2)
            screen.click(p, button: 1)
            let frame = try XCTUnwrap(screen.openMenu).frame
            XCTAssertEqual(rightToLeft ? frame.maxX : frame.minX, p.x, accuracy: 0.01)
        }
    }

    private func shot(_ source: String, _ options: [String], rightToLeft: Bool) throws -> TestPNG.Picture {
        try XCTUnwrap(TestPNG.decode(pictureData(make(source, rightToLeft: rightToLeft), ["--scale", "1"] + options)))
    }

    private func room(_ picture: TestPNG.Picture, _ area: CGRect) throws -> (left: Int, right: Int) {
        let page = picture.rgb(Int(area.minX) + 1, Int(area.minY) + 1)
        let columns = (Int(area.minX)..<Int(area.maxX)).filter { x in
            (Int(area.minY)..<Int(area.maxY)).contains { y in
                let pixel = picture.rgb(x, y)
                return abs(pixel.r - page.r) + abs(pixel.g - page.g) + abs(pixel.b - page.b) > 60
            }
        }
        return (try XCTUnwrap(columns.first) - Int(area.minX), Int(area.maxX) - 1 - (try XCTUnwrap(columns.last)))
    }

    func testTheEntriesOfAMenuStandOnTheSideOfTheInterface() throws {
        let source = "ZStack { TextField(\"Name\").fillWidth().frame(height: 280) }.fillWidth()", p = CGPoint(x: 210, y: 40)
        for rightToLeft in [false, true] {
            let picture = try shot(source, ["--menu", "210,40", "--wait", "1"], rightToLeft: rightToLeft)
            for row in try menu(at: p, rightToLeft: rightToLeft).rows {
                let room = try room(picture, row.frame.insetBy(dx: 1, dy: 4)), start = rightToLeft ? room.right : room.left
                XCTAssertEqual(start, 10, accuracy: 3, "\(row.command)")
                XCTAssertGreaterThan(rightToLeft ? room.left : room.right, 40, "\(row.command)")
            }
        }
    }

    func testTheLinesOfATooltipFollowTheirOwnLanguage() throws {
        let hebrew = "\u{05D4}\u{05D5}\u{05D3}\u{05E2}\u{05D4}", texts = [
            (Array(repeating: hebrew, count: 12).joined(separator: " ") + "\\n" + hebrew, true),
            (Array(repeating: "message", count: 9).joined(separator: " ") + "\\n\(hebrew) ok", false),
        ]
        for (text, startsRight) in texts {
            for rightToLeft in [false, true] {
                let source = "ZStack(alignment: .topLeading) { Rect().fill(\"#ffffff\").fillWidth().fillHeight().tooltip(\"\(text)\") }.fillWidth().fillHeight()"
                let picture = try shot(source, ["--hover", "20,20", "--wait", "1.5"], rightToLeft: rightToLeft)
                let screen = try open(source, rightToLeft: rightToLeft), type = screen.type
                var face = screen.painter.palette.face(.init())
                face.size = 11
                let block = type.block(Typesetter.Key(spans: [Span(text: text.replacingOccurrences(of: "\\n", with: "\n"), face: face)], width: 300, limit: 20))
                let last = block.lines - 1
                XCTAssertGreaterThan(last, 0)
                let line = CGRect(x: 28, y: 44 + CGFloat(block.baselines[last] - block.ascent),
                                  width: block.size.width.rounded(.up), height: CGFloat(block.ascent + block.descent))
                let room = try room(picture, line.insetBy(dx: -4, dy: 1))
                XCTAssertEqual(startsRight ? room.right : room.left, 4, accuracy: 3, text)
                XCTAssertGreaterThan(startsRight ? room.left : room.right, 40, text)
            }
        }
    }
}
