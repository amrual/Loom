import LoomCompiler
import LoomCore
import XCTest

final class EditorTreeModelTests: XCTestCase {
    func testChangingBranchesAdvancesTheHierarchyGeneration() throws {
        let document = try LoomCompiler.compile("""
        state show = false
        VStack {
            if show { Text("Added") } else { Text("Before") }
        }
        """)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        let root = try XCTUnwrap(runtime.root)
        let generation = runtime.hierarchyGeneration
        runtime.set("show", .bool(true))
        _ = runtime.flush()
        XCTAssertNotEqual(runtime.hierarchyGeneration, generation)
        let replacement = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        XCTAssertFalse(replacement.root === root)
    }

    func testReplacingTheSelectedBranchDetachesItsElement() throws {
        let document = try LoomCompiler.compile("""
        state show = true
        VStack {
            if show { Text("Selected").id("selected") } else { Text("Replacement") }
        }
        """)
        let runtime = try XCTUnwrap(LoomHeadlessPage.open(document: document, trust: .untrusted))
        let root = try XCTUnwrap(runtime.root)
        let branch = try XCTUnwrap(root.children.first)
        let selected = try XCTUnwrap(branch.children.first)
        XCTAssertEqual(selected.style.id, "selected")
        XCTAssertTrue(selected.parent === branch)
        XCTAssertTrue(branch.parent === root)

        runtime.set("show", .bool(false))
        _ = runtime.flush()
        XCTAssertNil(selected.parent)
    }
}
