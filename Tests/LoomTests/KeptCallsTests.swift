import LoomCompiler
import LoomCore
import XCTest

final class KeptCallsTests: XCTestCase {
    func testStudioCanReadTheRankedSectionsAndContinueAPage() throws {
        XCTAssertEqual(LoomDocText.words("TextField buttons"), ["text", "field", "button"])
        XCTAssertEqual(LoomDocText.queryTerms("scroll to bottom").map(\.text), ["scroll", "to", "bottom"])

        let page = LoomDocSection(id: "guide", title: "Scroll", kind: "guide", text: String(repeating: "Scroll to bottom\n", count: 100))
        let index = LoomDocIndex([page, page])
        let hit = try XCTUnwrap(index.rank("scroll to bottom", kinds: ["guide"]).first)
        XCTAssertEqual(hit.section, page)
        XCTAssertEqual(index.section("GUIDE"), page)
        var links: [String] = []
        let text = index.read("guide", limit: 1300) { id, part in
            links.append("\(id)/\(part)")
            return "next"
        }
        XCTAssertEqual(links, ["guide/2"])
        XCTAssertTrue(try XCTUnwrap(text).hasSuffix("… next: next"))
        let contents = LoomDocIndex.contents(page.text, title: page.title, part: 1, limit: 1300) { "part \($0)" }
        XCTAssertTrue(contents.hasSuffix("… next part: part 2"))
    }

    func testTheSevenCallsOfOtherRepositoriesKeepTheirAnswers() throws {
        let sections = LoomDocs.engineSections(libraries: .standard)
        XCTAssertFalse(LoomDocs.engineSections().contains { $0.kind == "library" })
        let long = LoomDocSection(id: "example/long", title: "Zzquokka", kind: "example", names: "zzquokka", text: String(repeating: "zzquokka é🙂\n", count: 600))
        var asked: [String] = []
        func link(_ id: String) -> String {
            asked.append(id)
            return "link\(asked.count)(\(id))"
        }
        let small = LoomDocIndex([long, LoomDocSection(id: "quokka", title: "Quokka", kind: "example", names: "quokka", text: "A short quokka.")])
        XCTAssertNil(small.search("zzmissing", read: link))
        XCTAssertEqual(small.search("quokka", read: link)?.contains("Read one with link1(<id>);"), true)
        XCTAssertEqual(small.search("zzquokka", read: link)?.hasSuffix("\n… continues: link3(example/long)"), true)
        XCTAssertEqual(asked, ["<id>", "<id>", "example/long"])
        XCTAssertFalse(sections.isEmpty)
        XCTAssertEqual(LoomDocIndex.clip("short", 8000), "short")
        XCTAssertEqual(LoomDocs.lookup("search zzqxv"), LoomDocs.noMatches("zzqxv"))

        let data = LoomCompletionData(prelude: "component SwitchRow(title: string, on: bool, id: string = \"\") { Text(title) }")
        func help(_ source: String) -> LoomSignatureHelp? { LoomCompletion.signatureHelp(source, cursor: source.utf16.count, data: data) }
        let row = try XCTUnwrap(help("SwitchRow(title: \"a\", "))
        XCTAssertEqual(row.name, "SwitchRow")
        XCTAssertEqual(row.parameters.map(\.name), ["title", "on", "id"])
        XCTAssertEqual(row.activeParameter, 1)
        let image = try XCTUnwrap(help("Image("))
        XCTAssertEqual(image.name, "Image")
        XCTAssertEqual(image.signature, "Image(name: string)")
        XCTAssertEqual(image.parameters.map(\.name), ["name"])
        XCTAssertEqual(image.activeParameter, 0)
        XCTAssertNil(help("Text(\"a\") "))
    }
}
