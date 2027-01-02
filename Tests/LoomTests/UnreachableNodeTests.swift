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

    func testAContractSeesTheRolesOfEachUseOfAComponentThatHidesThem() throws {
        let document = try LoomCompiler.compile("""
        component Mark(role, shown = false) { VStack { if shown { Rect().frame(width: 4).accessibility(role: role) } } }
        VStack { Mark("image") Mark("button") Mark("image") }
        """)
        let contract = LoomComponentContract(name: "Mark", family: "media", version: 1, summary: "", parameters: [], events: [:], ids: [], roles: ["image", "button"], sample: "")
        XCTAssertNil(contract.violation(in: document))
    }
}
