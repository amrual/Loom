@testable import LoomDesktop
@testable import LoomRenderer
import XCTest

final class SymbolFallbackTests: XCTestCase {
    private func star(_ view: String, icon: String = "star", rightToLeft: Bool = false) throws -> Data {
        let folder = try temporaryFolder()
        try Data("<svg width=\"24\" height=\"12\" viewBox=\"0 0 24 12\"><path d=\"M0 0H24V12H0Z\" fill=\"#00aa44\"/></svg>".utf8).write(to: folder.appendingPathComponent("\(icon).svg"))
        let page = folder.appendingPathComponent("page.loom"), file = folder.appendingPathComponent("shot.png")
        try Data("ZStack { \(view) }".utf8).write(to: page)
        var arguments = [page.path, "--icons", folder.path, "--size", "60,60", "--shot", file.path]
        if rightToLeft {
            let mock = folder.appendingPathComponent("mock.json")
            try Data("{\"direction\": \"rtl\"}".utf8).write(to: mock)
            arguments += ["--mock", mock.path]
        }
        let options = try Options(arguments)
        XCTAssertTrue(try runLed(Screen(options), options))
        return try Data(contentsOf: file)
    }

    private func bar(_ width: Int, _ height: Int) -> String { "Rect().fill(\"#00aa44\").frame(width: \(width), height: \(height))" }

    func testADocumentCanAskForASymbolOfTheIconSet() throws {
        let choice = { (name: String) in "if symbolAvailable(\"\(name)\") { \(self.bar(40, 20)) } else { \(self.bar(12, 6)) }" }
        for name in ["star", "lock.fill", "lock.shield.fill", "lock.shield", "xmark.octagon.fill", "xmark.diamond", "checkmark.diamond", "square.dashed", "rectangle.bottomthird.inset.filled"] {
            XCTAssertEqual(try star(choice(name)), try star(bar(40, 20)), name)
        }
        XCTAssertEqual(try star(choice("no.such.symbol")), try star(bar(12, 6)))
        XCTAssertEqual(try star(choice("Star/..")), try star(bar(12, 6)))
    }

    #if !os(macOS)
    func testANameWithoutAPictureStaysEmptyAndNotAvailable() throws {
        let blank = try star("Rect().frame(width: 40, height: 40)")
        XCTAssertEqual(try star("Image(\"photo.artframe\").symbol(size: 24).frame(width: 40, height: 40)"), blank)
        XCTAssertEqual(try star("if symbolAvailable(\"photo.artframe\") { \(bar(40, 20)) } else { \(bar(12, 6)) }"), try star(bar(12, 6)))
    }
    #endif

    private func room(_ view: String, rightToLeft: Bool = false, column: Bool = false) throws -> Data {
        let stack = column ? "VStack(spacing: 0)" : "HStack(spacing: 0)"
        return try star("\(stack) { \(view) \(bar(4, 4)) }.frame(width: 60, height: 60)", rightToLeft: rightToLeft)
    }

    #if !os(macOS)
    func testASymbolTakesTheBoxOfTheMacWhatEverItsDrawingIs() throws {
        for (name, size, width, height) in [("lock.fill", 15, 14, 17), ("chevron.right", 19, 14, 20), ("star.fill", 24, 31, 29), ("laptopcomputer", 12, 20, 12), ("sidebar.left", 15, 22, 16)] {
            let symbol = "Image(\"\(name)\").symbol(size: \(size)).opacity(0)"
            XCTAssertEqual(try room(symbol), try room("Rect().frame(width: \(width), height: \(height)).opacity(0)"), name)
            XCTAssertEqual(try room(symbol, column: true), try room("Rect().frame(width: \(width), height: \(height)).opacity(0)", column: true), name)
        }
        XCTAssertNotEqual(try room("Image(\"lock.fill\").symbol(size: 15).opacity(0)", column: true), try room("Rect().frame(width: 14, height: 14).opacity(0)", column: true))
    }
    #endif
}
