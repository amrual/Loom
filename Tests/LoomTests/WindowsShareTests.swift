import Foundation
import XCTest
import LoomCompiler
import LoomCore

final class WindowsShareTests: XCTestCase {
    #if os(Windows)
    func testAScreenOnAShareReadsItsImports() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let pages = folder.appendingPathComponent("Loom/pages", isDirectory: true)
        try FileManager.default.createDirectory(at: pages, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        try #"component Tile(text) { Text(text).id("tile") }"#.write(to: folder.appendingPathComponent("Loom/parts.loom"), atomically: true, encoding: .utf8)
        try "import parts from \"../parts.loom\"\nparts.Tile(text: \"Ready\")".write(to: pages.appendingPathComponent("home.loom"), atomically: true, encoding: .utf8)
        try "secret".write(to: folder.appendingPathComponent("outside.loom"), atomically: true, encoding: .utf8)
        try XCTSkipUnless(FileManager.default.fileExists(atPath: "//localhost/C$"), "the drives of this computer are not shared")

        let share = URL(fileURLWithPath: #"\\localhost\"# + folder.path.prefix(1) + "$" + folder.path.dropFirst(2), isDirectory: true)
        let screen = share.appendingPathComponent("Loom/pages/home.loom")
        let built = try LoomScreenBuild.compile(file: screen, prelude: LoomCompiler.PreparedPrelude(""), libraries: .standard)
        XCTAssertNotNil(built.binary)
        XCTAssertEqual(built.inputs.map { URL(fileURLWithPath: $0.path).lastPathComponent }, ["home.loom", "parts.loom"])
        XCTAssertTrue(built.inputs.allSatisfy { $0.path.hasPrefix("//localhost/") }, "\(built.inputs)")

        let files = LoomScreenBuild.moduleFiles(root: share.appendingPathComponent("Loom", isDirectory: true))
        XCTAssertEqual(try files("pages/../parts.loom", nil).id, built.inputs.last?.path)
        XCTAssertThrowsError(try files("../outside.loom", nil)) { XCTAssertTrue("\($0)".contains("leaves the source directory"), "\($0)") }
        XCTAssertThrowsError(try files("missing.loom", nil)) { XCTAssertEqual("\($0)", "module file not found or unreadable") }
    }
    #endif
}
