@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import XCTest

final class ImageShotTests: XCTestCase {
    private func shot(_ body: String, scrolledBy offset: CGFloat = 0, steps: [String] = []) throws -> Data {
        let folder = try temporaryFolder()
        for (name, color, ratio) in [("red", "#ff0000", "xMidYMid"), ("blue", "#0000ff", "xMidYMid"), ("loose", "#ff0000", "none")] {
            let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"10\" preserveAspectRatio=\"\(ratio)\"><rect width=\"10\" height=\"10\" fill=\"\(color)\"/></svg>"
            try svg.write(to: folder.appendingPathComponent(name + ".svg"), atomically: true, encoding: .utf8)
        }
        for (name, size, middle) in [("tile", (10, 10), (4, 3)), ("wide", (40, 20), (34, 13))] {
            let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"\(size.0)\" height=\"\(size.1)\"><rect width=\"\(size.0)\" height=\"\(size.1)\" fill=\"#ff0000\"/><rect x=\"2\" y=\"3\" width=\"\(middle.0)\" height=\"\(middle.1)\" fill=\"#0000ff\"/></svg>"
            try svg.write(to: folder.appendingPathComponent(name + ".svg"), atomically: true, encoding: .utf8)
        }
        let devkit = (0..<4).reduce(URL(fileURLWithPath: #filePath)) { path, _ in path.deletingLastPathComponent() }
        try FileManager.default.copyItem(at: devkit.appendingPathComponent("media/fixtures/sample.png"), to: folder.appendingPathComponent("photo.png"))
        try XCTUnwrap(Data(base64Encoded: "iVBORw0KGgoAAAANSUhEUgAAABgAAAAYCAIAAABvFaqvAAAAIklEQVR42mP4z8BAFcQwatAAGYRf8ahBowaN5rVRg0aYQQBlWz3fSQnAggAAAABJRU5ErkJggg==")).write(to: folder.appendingPathComponent("plate.png"))
        try "{\"photo\": {\"file\": \"photo.png\"}, \"plate\": {\"file\": \"plate.png\"}}".write(to: folder.appendingPathComponent("icons.json"), atomically: true, encoding: .utf8)
        let media = folder.appendingPathComponent("media.json")
        try "{\"stencil\": \"photo.png\"}".write(to: media, atomically: true, encoding: .utf8)
        let page = folder.appendingPathComponent("page.loom"), file = folder.appendingPathComponent("shot.png")
        try "ZStack { \(body) }".write(to: page, atomically: true, encoding: .utf8)
        let options = try Options([page.path, "--icons", folder.path, "--media", media.path, "--size", "60x60", "--shot", file.path] + steps + ["--wait", "0.5"])
        let screen = try Screen(options)
        if offset > 0 {
            screen.frame(CGSize(width: 60, height: 60), scale: 1, time: 0)
            XCTAssertTrue(screen.scroll(CGPoint(x: 30, y: 30), dx: 0, dy: -offset, precise: true))
        }
        XCTAssertTrue(try runLed(screen, options))
        return try Data(contentsOf: file)
    }

    func testAnSVGIconIsSliced() throws {
        let wide = try shot("Image(\"wide\").frame(width: 40, height: 20)")
        for mode in ["slice 3 2 4 4", "nine 3,2,4,4"] {
            XCTAssertEqual(try shot("Image(\"tile\").contentMode(\"\(mode)\").frame(width: 40, height: 20)"), wide, mode)
        }
    }
}
