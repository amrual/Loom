@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class SearchFieldTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 300, height: 30) }

    private func value(_ screen: Screen) -> String? {
        events = []
        screen.send("read")
        return events.last
    }

    private static func bound(_ query: String, _ options: String = "", chrome: Bool = true) -> String {
        """
        state query = "\(query)"
        on read() { emit("query", query) }
        VStack { SearchField("Search", text: $query, chrome: \(chrome))\(options) }
        """
    }

    func testThemeIconsTintOnlyTheMagnifierAndTokenClearButton() throws {
        let folder = try temporaryFolder()
        func icon(_ name: String, _ color: String) throws {
            let svg = "<svg width=\"16\" height=\"16\" viewBox=\"0 0 16 16\"><path d=\"M0 0H16V16H0Z\" fill=\"\(color)\"/></svg>"
            try Data(svg.utf8).write(to: folder.appendingPathComponent(name + ".svg"))
        }
        func shot(_ field: String) throws -> Data {
            let page = folder.appendingPathComponent("page.loom"), file = folder.appendingPathComponent("shot.png")
            try Data("state query = \"a\"\nVStack { \(field).frame(width: 300, height: 30) }".utf8).write(to: page)
            let options = try Options([page.path, "--icons", folder.path, "--size", "300x30", "--shot", file.path])
            XCTAssertTrue(try runLed(Screen(options), options))
            return try Data(contentsOf: file)
        }
        let search = "SearchField(\"Find\", text: $query)", tinted = search + ".tint(.red)"
        let tokens = "TokenField(\"Find\", text: $query, tokens: [[\"id\": 1, \"title\": \"One\"]])"
        let plain = try shot(search), token = try shot(tokens)
        try icon("searchField", "#00ff00")
        let green = try shot(search), red = try shot(tinted)
        XCTAssertNotEqual(green, plain)
        try icon("searchField", "#0000ff")
        XCTAssertNotEqual(try shot(search), green)
        XCTAssertEqual(try shot(tinted), red)
        try icon("searchClear", "#00ff00")
        let clear = try shot(tinted), chip = try shot(tokens)
        XCTAssertNotEqual(clear, red)
        XCTAssertNotEqual(chip, token)
        try icon("searchClear", "#0000ff")
        XCTAssertNotEqual(try shot(tinted), clear)
        XCTAssertEqual(try shot(tokens), chip)
    }
}
