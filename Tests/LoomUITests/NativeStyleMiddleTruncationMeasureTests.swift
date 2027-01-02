import AppKit
import XCTest
@testable import LoomCompiler
@testable import LoomCore
@testable import LoomUI

final class NativeStyleMiddleTruncationMeasureTests: XCTestCase {
    private func literal(_ text: String) -> String {
        "\"" + text.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"").replacingOccurrences(of: "\n", with: "\\n") + "\""
    }

    private func source(width: Int, limit: Int) -> String {
        let titles = CenteredMiddleTruncationMeasureTests.titles.map(literal).joined(separator: ", ")
        return """
        import text
        func size(t) = text.measure(t, ["style": "appText", "truncation": "middle"], \(width), \(limit))
        Text(join(map([\(titles)], t => fixed(size(t)[0], 4) + " " + fixed(size(t)[1], 4)), ";")).id("sizes")
        """
    }

    private func measured(_ theme: LoomTheme, width: Int, limit: Int) throws -> [[Double]] {
        let document = try Document(data: LoomCompiler.compile(source(width: width, limit: limit), trust: .app).encoded())
        let view = openPage(document: document, context: LoomUIContext(theme: theme, localize: { $0 }), frame: NSRect(x: 0, y: 0, width: 400, height: 200), trust: .app, rendersInitially: false)
        view.updateNow()
        return try XCTUnwrap(view.element(id: "sizes")?.style.text).components(separatedBy: ";").map { try $0.split(separator: " ").map { try XCTUnwrap(Double($0)) } }
    }

    func testNativeStyleMeasuresLikeTheLegacyTitleLayoutInTheRegisteredFont() throws {
        let fonts = try [NSFont.systemFont(ofSize: 13), XCTUnwrap(NSFont(name: "Georgia", size: 13)), XCTUnwrap(NSFont(name: "Avenir Next", size: 15)), XCTUnwrap(NSFont(name: "Helvetica Neue", size: 11))]
        for font in fonts {
            var theme = LoomTheme.light
            theme.nativeFonts["appText"] = font
            for width in [70, 54] {
                for limit in [1, 2] {
                    let sizes = try measured(theme, width: width, limit: limit)
                    XCTAssertEqual(sizes.count, CenteredMiddleTruncationMeasureTests.titles.count)
                    for (title, size) in zip(CenteredMiddleTruncationMeasureTests.titles, sizes) {
                        let attributed = NSAttributedString(string: title, attributes: [.font: font, .foregroundColor: NSColor.textColor])
                        let legacy = TextSystem.shapeAttributedText(attributed, maxWidth: CGFloat(width), alignment: .center, lineLimit: limit, truncation: .middle)
                        let label = "\(font.fontName) \(title) \(width) \(limit)"
                        XCTAssertEqual(size[0], Double(legacy?.size.width ?? 0), accuracy: 0.001, label)
                        XCTAssertEqual(size[1], Double(legacy?.size.height ?? 0), accuracy: 0.001, label)
                    }
                }
            }
        }
    }
}
