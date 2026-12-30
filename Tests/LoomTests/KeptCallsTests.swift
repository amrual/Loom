import LoomCompiler
import LoomCore
import XCTest

final class KeptCallsTests: XCTestCase {
    func testTheSevenCallsOfOtherRepositoriesKeepTheirAnswers() throws {
        let sections = LoomDocs.engineSections(libraries: .standard)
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
        XCTAssertEqual(LoomDocIndex.clip("é🙂\nшар\nend", 9), "é🙂")
        XCTAssertEqual(LoomDocIndex.clip("é🙂", 3), "")

        XCTAssertTrue(LoomDocs.noMatches("zzqxv").hasPrefix("No line or section of the docs mentions zzqxv.\n"))
        XCTAssertTrue(LoomDocs.noMatches("zzqxv button").contains("\n- zzqxv: no lines\n- button: "))
        XCTAssertEqual(LoomDocs.lookup("search zzqxv"), LoomDocs.noMatches("zzqxv"))

        let padding = try XCTUnwrap(LoomDocs.lookup("padding"))
        XCTAssertTrue(padding.contains("padding") && padding.utf8.count <= 4000)
        let cut = try XCTUnwrap(LoomDocs.lookup("padding", limit: 200))
        XCTAssertTrue(cut.utf8.count <= 200 && cut.hasSuffix("… cut at 200 bytes; read the whole topic with `loomc docs <topic>`"))
        XCTAssertNil(LoomDocs.lookup("NoSuchSymbol"))

        let messy = "Screen {\nCard {\n  Text(\"a\")\n.padding(4)\n}\n\n\n}\n"
        XCTAssertEqual(LoomFormatter.format(messy), "Screen {\n    Card {\n        Text(\"a\")\n            .padding(4)\n    }\n\n}\n")
        XCTAssertEqual(LoomFormatter.format("VStack {\nText(1)\n}", indent: "\t"), "VStack {\n\tText(1)\n}")

        let data = LoomCompletionData(prelude: "component SwitchRow(title: string, on: bool, id: string = \"\") { Text(title) }")
        func signature(_ source: String) -> String? { LoomCompletion.signature(source, cursor: source.utf16.count, data: data) }
        XCTAssertEqual(signature("SwitchRow(title: \"a\", "), "SwitchRow(title: on: id:)")
        XCTAssertEqual(signature("Image("), "Image(\"name\")")
        XCTAssertNil(signature("Text(\"a\") "))
    }
}
