@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class IconSetTests: XCTestCase {
    private var folder = URL(fileURLWithPath: "/")

    override func setUpWithError() throws {
        folder = try temporaryFolder()
        let square = try LoomSVG.compile(##"<svg width="20" height="10"><rect width="20" height="10" fill="#ff0000"/></svg>"##).vector
        try Data(LoomVectorTable.encode([("card", square)])).write(to: folder.appendingPathComponent("icons.lvt"))
    }

    private func shot(_ body: String, _ arguments: [String] = []) throws -> Data {
        let page = folder.appendingPathComponent("page.loom"), file = folder.appendingPathComponent("shot.png")
        try "ZStack { \(body) }".write(to: page, atomically: true, encoding: .utf8)
        let options = try Options([page.path, "--size", "60x60", "--shot", file.path] + arguments)
        XCTAssertTrue(try runLed(Screen(options), options))
        return try Data(contentsOf: file)
    }

    func testACheckmarkOfASetFillsItsFrame() throws {
        let set = ["--icons", folder.appendingPathComponent("icons.lvt").path], frame = ".frame(width: 40, height: 40)"
        XCTAssertEqual(try shot("Image(\"card\").checkmark(\"card\").selected(true)" + frame, set), try shot("Image(\"card\")" + frame, set))
    }

    func testASetLeavesOtherNamesMissing() throws {
        let images = try Images(icons: folder.appendingPathComponent("icons.lvt"), media: nil)
        XCTAssertEqual(images.size("card"), CGSize(width: 20, height: 10))
        XCTAssertTrue(images.takesInk("card"))
        XCTAssertNil(images.art("bell"))
        XCTAssertNil(images.art("theme:card:red"))
        XCTAssertFalse(images.takesInk("bell"))
    }

    func testTheTintAndPlateOfAnIconAreReadWithTheIndex() throws {
        try #"<svg width="20" height="10"><rect width="20" height="10"/></svg>"#.write(to: folder.appendingPathComponent("card.svg"), atomically: true, encoding: .utf8)
        try ##"{"badge": {"file": "card.svg", "tint": "#ff0000", "plate": "round:palette.accent:2:24", "flip": true}, "plain": {"file": "card.svg", "plate": "round:red:2", "zoom": 1.5}}"##
            .write(to: folder.appendingPathComponent("icons.json"), atomically: true, encoding: .utf8)
        let images = try Images(icons: folder, media: nil)
        guard case let .vector(_, badge)? = images.art("badge"), case let .vector(_, plain)? = images.art("plain"), case let .vector(_, named)? = images.art("theme:card:red:0.5") else {
            return XCTFail("the drawings are missing")
        }
        XCTAssertEqual(badge.tint, ColorRef(string: "#ff0000"))
        XCTAssertEqual([badge.base?.inset, badge.base?.side], [2, 24])
        XCTAssertEqual(badge.base?.shape, "round")
        XCTAssertEqual(badge.base?.color, ColorRef(string: "palette.accent"))
        XCTAssertEqual(badge.flip, true)
        XCTAssertEqual(images.size("badge"), CGSize(width: 24, height: 24))
        XCTAssertNil(plain.base)
        XCTAssertNil(plain.tint)
        XCTAssertEqual(images.size("plain"), CGSize(width: 30, height: 15))
        XCTAssertEqual(named.tint, ColorRef(string: "red@0.5"))
    }

    func testADamagedSetIsReported() throws {
        let file = folder.appendingPathComponent("broken.lvt")
        try Data("nothing".utf8).write(to: file)
        XCTAssertThrowsError(try Images(icons: file, media: nil)) { XCTAssertTrue($0 is LoomVectorTable.FormatError) }
    }
}
