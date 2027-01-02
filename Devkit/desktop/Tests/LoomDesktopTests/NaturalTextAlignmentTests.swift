@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import XCTest

final class NaturalTextAlignmentTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 260, height: 80) }
    private static let english = #"["image": "english", "text": "*"], ["text": " A long English heading"]"#
    private static let hebrew = #"["text": "שלום", "link": "home"], ["image": "hebrew", "text": "*"]"#

    private struct Shown: Equatable {
        var images: [String: Double] = [:]
        var link = CGRect.null
    }

    private func box(in picture: TestPNG.Picture, matching: (Int, Int, Int) -> Bool) -> CGRect? {
        var minX = picture.width, maxX = -1, minY = picture.height, maxY = -1
        for y in 0..<picture.height {
            for x in 0..<picture.width {
                let c = picture.rgb(x, y)
                if matching(c.r, c.g, c.b) {
                    minX = min(minX, x); maxX = max(maxX, x)
                    minY = min(minY, y); maxY = max(maxY, y)
                }
            }
        }
        return maxX >= minX ? CGRect(x: minX, y: minY, width: maxX - minX + 1, height: maxY - minY + 1) : nil
    }

    private func show(_ lines: [String], _ modifiers: String, rightToLeft: Bool = false) throws -> (shown: Shown, screen: Screen) {
        let source = "VStack(alignment: .leading) { Text(spans: [\(lines.joined(separator: #", ["text": "\n"], "#))]).font(size: 13)\(modifiers) }.onLink { emit(\"open\", url) }"
        let screen = try make(source, rightToLeft: rightToLeft)
        screen.images.wear(icons: nil, pictures: { name in
            let pixel: [UInt8]
            switch name {
            case "english": pixel = [0, 0, 255, 255]
            case "hebrew": pixel = [0, 255, 0, 255]
            default: return nil
            }
            return (Array(repeating: pixel, count: 64).flatMap { $0 }, 8, 1)
        })
        let png = try XCTUnwrap(TestPNG.decode(paintedData(size) { _ in screen.frame(self.size, scale: 1, time: 0) }))
        var shown = Shown()
        if let frame = box(in: png, matching: { $0 > 200 && $1 < 40 && $2 < 40 }) { shown.images["english"] = Double(frame.minX) }
        if let frame = box(in: png, matching: { $0 < 40 && $1 > 200 && $2 < 40 }) { shown.images["hebrew"] = Double(frame.minX) }
        shown.link = try XCTUnwrap(screen.accessNodes().first { $0.role == .link }).frame
        return (shown, screen)
    }

    func testEveryLineStartsOnTheSideOfItsOwnScript() throws {
        for lines in [[Self.english, Self.hebrew], [Self.hebrew, Self.english]] {
            for indent in ["", ".firstLineIndent(24)"] {
                let leading = try show(lines, ".textAlign(.leading)" + indent).shown, trailing = try show(lines, ".textAlign(.trailing)" + indent).shown
                let expected = Shown(images: ["english": try XCTUnwrap(leading.images["english"]), "hebrew": try XCTUnwrap(trailing.images["hebrew"])], link: trailing.link)
                XCTAssertGreaterThan(expected.images["hebrew"]!, try XCTUnwrap(leading.images["hebrew"]) + 40)
                XCTAssertEqual(try show(lines, ".textAlign(.natural)" + indent).shown, expected)
                XCTAssertEqual(try show(lines, ".textAlign(.natural).fillWidth()" + indent).shown, expected)
            }
        }
    }
}
