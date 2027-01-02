import LoomCompiler
import LoomCore
import XCTest

final class VMSafetyTests: XCTestCase {
    func testStandaloneBindingsRestoreTheOuterEnvironment() throws {
        final class Host: LoomEnvironment {
            var calls: [Int32] = []
            func localized(_ key: String) -> String { "outer" }
            func host(_ index: Int32, _ args: [Value]) -> Value {
                calls.append(index)
                return builtin("l10n", args, DefaultEnvironment(strings: ["key": "inner"]))
            }
        }
        let host = Host()
        let own = LoomLibrary(name: "own", summary: "", functions: [LoomFunction("nested", ["key"], summary: "")])
        let page = try LoomCompiler.compile("import own\nstate input = \"key\"\nVStack { let result = [own.nested(input), l10n(input)]; Text(str(result)) }", libraries: LoomLibraries([own]))
        let plan = try XCTUnwrap(LoomValuePlan(document: page, input: "input"))
        XCTAssertEqual(plan.evaluate("key", environment: host), .list(["inner", "outer"]))
        XCTAssertEqual(host.calls, [0])
    }
}
