import LoomCompiler
import LoomCore
import XCTest

final class UnreachableNodeTests: XCTestCase {
    func testAContractSeesTheViewsOfABranchThatIsNotShown() throws {
        let source = { (cutout: String) in "component Frame(cutout) { VStack { if cutout != \"\" { Rect().id(\"scrim\").accessibilityRole(\"image\") } else { Rect().id(\"border\") } } }\nFrame(\"\(cutout)\")" }
        let contract = LoomComponentContract(name: "Frame", family: "media", version: 1, summary: "", parameters: ["cutout"], events: [:], ids: ["scrim", "border"], roles: ["image"], sample: "\"\"")
        let plain = try LoomCompiler.compile(source("")), cut = try LoomCompiler.compile(source("M0 0"))
        XCTAssertEqual(plain.nodeCount, 4)
        for document in [plain, cut, try Document(data: plain.encoded())] {
            XCTAssertNil(contract.violation(in: document))
            XCTAssertEqual(LoomScreenContract(document).ids, ["border", "scrim"])
        }
        XCTAssertTrue(LoomScreenContract(cut).accepts(LoomScreenContract(plain)))
        XCTAssertEqual(try LoomCompiler.compile("VStack { if false { Rect().id(\"a\") } else { Rect().id(\"a\") } }").nodeCount, 2)
        XCTAssertTrue(plain.meta.isEmpty)
    }

    func testAContractSeesTheNamesOfEachUseOfAComponentThatHidesThem() throws {
        func ids(_ body: String, _ uses: String, _ other: String = "") throws -> [String] {
            let document = try LoomCompiler.compile("\(other)component Row(name, shown = false) { \(body) }\nVStack { \(uses) }")
            XCTAssertEqual(LoomScreenContract(try Document(data: document.encoded())), LoomScreenContract(document))
            return LoomScreenContract(document).ids
        }
        let direct = "if shown { Text(name).id(name) } else { Text(name) }"
        XCTAssertEqual(try ids(direct, "Row(\"a\") Row(\"b\") Row(\"c\")"), ["a", "b", "c"])
        XCTAssertEqual(try ids(direct, "Row(\"a\", shown: true) Row(\"b\") Row(\"c\", shown: true)"), ["a", "b", "c"])
        let nested = "if shown { VStack { if name == \"b\" { Text(\"x\") } else { Text(name).id(\"row-\" + name) } } } else { Text(name) }"
        XCTAssertEqual(try ids(nested, "Row(\"a\") Row(\"b\") Row(\"c\")"), ["row-a", "row-b", "row-c"])
        XCTAssertEqual(try ids("if shown { Text(name).id(\"title\") } else { Text(name) }", "Row(\"a\") Row(\"b\")"), ["title"])
        let inner = "if shown { Mark(name) Mark(\"fixed\") } else { Text(name) }"
        let mark = "component Mark(id, visible = false) { if visible { Text(id).id(id) } else { Text(id) } }\n"
        XCTAssertEqual(try ids(inner, "Row(\"a\") Mark(\"b\") Row(\"b\") Row(\"c\") Row(\"c\")", mark), ["a", "b", "c", "fixed"])
        XCTAssertEqual(try ids(inner, "Mark(\"a\") Row(\"a\") Row(\"b\") Mark(\"d\")", mark), ["a", "b", "d", "fixed"])
        for body in ["let key = name + \"!\" if shown { Text(key).id(key) }", "if shown { let key = name + \"!\" Text(key).id(key) }", "let row = [\"key\": name + \"!\"] if shown { Text(name).id(row.key) }"] {
            XCTAssertEqual(try ids("VStack { \(body) }", "for item in rows { Row(item) } Row(\"a\") Row(\"b\") for item in rows { Row(item) }", "state rows = [\"x\"]\n"), ["a!", "b!"])
            XCTAssertEqual(try ids("VStack { \(body) }", "Row(\"a\") Row(\"b\") Row(\"c\", shown: true) Row(\"b\")"), ["a!", "b!", "c!"])
            let outer = "component Outer(title, open = false) { VStack { if open { Row(title) Row(\"in-\" + title) } } }\n"
            XCTAssertEqual(try ids("VStack { \(body) }", "Outer(\"a\") Outer(\"b\") Outer(\"a\", open: true)", outer), ["a!", "b!", "in-a!", "in-b!"])
        }
        let joined = "let key = name + \"!\" if shown { VStack { slot part(key) } } else { Text(name) }"
        XCTAssertEqual(try ids(joined, "Row(\"a\") { slot part(key) { Text(key).id(\"s\" + key) } } Row(\"b\") { slot part(key) { Text(key).id(\"t\" + key) } }"), ["sa!", "tb!"])
    }

    func testAContractSeesTheRolesOfEachUseOfAComponentThatHidesThem() throws {
        let document = try LoomCompiler.compile("""
        component Mark(role, shown = false) { VStack { if shown { Rect().frame(width: 4).accessibility(role: role) } } }
        VStack { Mark("image") Mark("button") Mark("image") }
        """)
        let contract = LoomComponentContract(name: "Mark", family: "media", version: 1, summary: "", parameters: [], events: [:], ids: [], roles: ["image", "button"], sample: "")
        XCTAssertNil(contract.violation(in: document))
    }
}
