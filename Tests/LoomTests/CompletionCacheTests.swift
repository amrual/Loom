import LoomCore
import XCTest
@testable import LoomCompiler

final class CompletionCacheTests: XCTestCase {
    func testChangingPermissionsAndHostVocabularyRefreshesCompletions() {
        let library = LoomLibrary(name: "desk", summary: "", functions: [
            LoomFunction("status", access: .user, permission: "read", summary: "Status")
        ])
        var data = LoomCompletionData(images: ["page"], libraries: [library], trust: .user, grantedPermissions: [])
        func labels(_ source: String) -> [String] {
            LoomCompletion.complete(source, cursor: source.utf16.count, data: data).items.map(\.label)
        }
        let call = "import desk\nText(str(desk.st"
        XCTAssertFalse(labels(call).contains("status"))
        data.grantedPermissions = ["read"]
        XCTAssertTrue(labels(call).contains("status"))
        data.grantedPermissions = []
        XCTAssertFalse(labels(call).contains("status"))
        XCTAssertEqual(labels("Image(\"pa"), ["page"])
        data.images = ["paper"]
        XCTAssertEqual(labels("Image(\"pa"), ["paper"])
        data.pluginExtensionPoints = [LoomDocEntry(name: "panel", category: "Panels", kind: .string, signature: "panel", summary: "Open a panel")]
        XCTAssertEqual(labels("context.point == \"pa"), ["panel"])
        data.pluginExtensionPoints = []
        XCTAssertEqual(labels("context.point == \"pa"), [])
    }

    func testCompletionSymbolCacheUsesExactSourcePositionsAndRefreshesAfterEdits() throws {
        let uncached = LoomCompletionData()
        let cached = LoomCompletionData()

        func stateEntry(_ source: String, data: LoomCompletionData) throws -> LoomDocEntry {
            let entries = LoomCompletion.browserSections(source: source, data: data, query: "picked").flatMap(\.items)
            return try XCTUnwrap(entries.first { $0.name == "picked" && $0.kind == .state })
        }

        let suffix = "\r\nstate picked: int = 0\r\nText(picked)"
        let composed = "// Café 👩🏽‍💻" + suffix
        let decomposed = "// Cafe\u{301} 👩🏽‍💻" + suffix
        XCTAssertEqual(composed, decomposed)

        let original = try stateEntry(composed, data: cached)
        XCTAssertEqual(try stateEntry(composed, data: cached), original)
        let fresh = try stateEntry(decomposed, data: uncached)
        XCTAssertNotEqual(fresh.sourceLocation, original.sourceLocation)
        XCTAssertEqual(try stateEntry(decomposed, data: cached), fresh)

        let edited = decomposed.replacingOccurrences(of: "int = 0", with: "string = \"sample\"")
        let updated = try stateEntry(edited, data: cached)
        XCTAssertEqual(updated, try stateEntry(edited, data: uncached))
        XCTAssertEqual(updated.signature, "state picked: string")
    }

    func testAPreludeThatOnlyLooksTheSameIsReadAgain() {
        for name in ["Caf\u{e9}", "Cafe\u{301}", "Caf\u{e9}"] {
            let data = LoomCompletionData(prelude: "component \(name)() { Text(\"a\") }")
            let labels = LoomCompletion.complete("Caf", cursor: 3, data: data).items.map { Array($0.label.utf8) }
            XCTAssertTrue(labels.contains(Array(name.utf8)), name)
        }
    }

    func testAnEditorIsKeptUntilItsWordsChange() {
        var data = LoomCompletionData()
        _ = LoomCompletion.complete("VSt", cursor: 3, data: data)
        weak var first = data.editor.object
        _ = LoomCompletion.complete("Text(\"b\")\nVSta", cursor: 14, data: data)
        XCTAssertTrue(first != nil && first === data.editor.object)
        data.images = ["page"]
        XCTAssertNil(first)
        XCTAssertNil(data.editor.object)
    }
}
