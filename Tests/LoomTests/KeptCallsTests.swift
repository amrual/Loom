import LoomCompiler
import LoomCore
import XCTest

final class KeptCallsTests: XCTestCase {
    func testStudioCanReadTheRankedSectionsAndContinueAPage() throws {
        XCTAssertEqual(LoomDocText.words("TextField buttons"), ["text", "field", "button"])
        let terms = LoomDocText.queryTerms("scroll to bottom")
        XCTAssertEqual(terms.map(\.text), ["scroll", "to", "bottom"])
        XCTAssertEqual(terms.map(\.phrase), [true, false, true])

        let page = LoomDocSection(id: "guide", title: "Scroll", kind: "guide", text: String(repeating: "Scroll to bottom\n", count: 100))
        let index = LoomDocIndex([page, page])
        let hits = index.rank("scroll to bottom", kinds: ["guide"])
        XCTAssertEqual(hits.map(\.section), [page])
        let hit = try XCTUnwrap(hits.first)
        XCTAssertEqual(hit.parts.count, terms.count)
        XCTAssertTrue(hit.matched.contains("scroll"))
        XCTAssertGreaterThan(hit.score, 0)
        XCTAssertTrue(index.rank("scroll", limit: 0).isEmpty)
        XCTAssertEqual(index.section("GUIDE"), page)
        var links: [String] = []
        let text = index.read("guide", limit: 1300) { id, part in
            links.append("\(id)/\(part)")
            return "next"
        }
        XCTAssertEqual(links, ["guide/2"])
        XCTAssertTrue(try XCTUnwrap(text).hasSuffix("… next: next"))
        let contents = LoomDocIndex.contents(page.text, title: page.title, part: 1, limit: 1300) { "part \($0)" }
        XCTAssertTrue(contents.hasPrefix("Scroll: part 1 of 2"))
        XCTAssertTrue(contents.hasSuffix("… next part: part 2"))
    }

    func testAnOversizedLibraryKeepsTheCatalogAndPages() {
        let demo = LoomLibrary(name: "demo", summary: String(repeating: "a", count: 65536), functions: [])
        let libraries = LoomLibraries([demo])
        let builtins = LoomDocs.catalogSections() + LoomDocs.pageSections()
        let expected = builtins + LoomDocs.librarySections(libraries)
        let sections = LoomDocs.engineSections(libraries: libraries)
        XCTAssertFalse(builtins.isEmpty)
        XCTAssertEqual(sections.count, expected.count)
        XCTAssertTrue(sections == expected)
        XCTAssertEqual(LoomDocs.engineSections(libraries: libraries, skipLibraries: ["demo"]), builtins)

        let small = LoomLibraries([LoomLibrary(name: "demo", summary: "0123456789", functions: [])])
        XCTAssertEqual(LoomDocs.engineSections(libraries: small).count, builtins.count + 1)
    }

    func testTheSevenCallsOfOtherRepositoriesKeepTheirAnswers() throws {
        let sections = LoomDocs.engineSections(libraries: .standard)
        XCTAssertEqual(sections, LoomDocs.catalogSections() + LoomDocs.pageSections() + LoomDocs.librarySections(.standard))
        let kinds = Set(sections.map(\.kind))
        XCTAssertTrue(kinds.isSuperset(of: ["view", "modifier", "function", "library"]))
        XCTAssertFalse(LoomDocs.engineSections().contains { $0.kind == "library" })
        let names = Set(LoomLibraries.standard.libraries.keys)
        XCTAssertEqual(LoomDocs.engineSections(libraries: .standard, skipLibraries: names).count, LoomDocs.engineSections().count)

        let long = LoomDocSection(id: "example/long", title: "Zzquokka", kind: "example", names: "zzquokka", text: String(repeating: "zzquokka é🙂\n", count: 600))
        let index = LoomDocIndex(sections + [long])
        let found = try XCTUnwrap(index.search("zzquokka", budget: 6000) { "widget_docs(\"\($0)\")" })
        XCTAssertTrue(found.hasPrefix("1 section for \"zzquokka\", best first. Read one with widget_docs(\"<id>\"); a long one continues with part 2, 3, …\n"))
        XCTAssertTrue(found.hasSuffix("\n… continues: widget_docs(\"example/long\")"))
        XCTAssertLessThan(found.utf8.count, 6100)
        XCTAssertNil(index.search("zzquokka", kinds: ["view"]) { $0 })
        XCTAssertNil(index.search("zzquokka", maxHits: 0) { $0 })

        var asked: [String] = []
        func link(_ id: String) -> String {
            asked.append(id)
            return "link\(asked.count)(\(id))"
        }
        let small = LoomDocIndex([long, LoomDocSection(id: "quokka", title: "Quokka", kind: "example", names: "quokka", text: "A short quokka.")])
        XCTAssertNil(small.search("zzmissing", read: link))
        XCTAssertEqual(asked, [])
        XCTAssertEqual(small.search("quokka", read: link)?.contains("Read one with link1(<id>);"), true)
        XCTAssertEqual(asked, ["<id>"])
        XCTAssertEqual(small.search("zzquokka", read: link)?.hasSuffix("\n… continues: link3(example/long)"), true)
        XCTAssertEqual(asked, ["<id>", "<id>", "example/long"])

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
