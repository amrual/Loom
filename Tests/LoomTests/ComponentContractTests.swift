import XCTest
import LoomCore
@testable import LoomCompiler

final class ComponentContractTests: XCTestCase {
    func testScreenContractsCompareOnlyTheEventsTheHostSees() throws {
        func screen(_ body: String) throws -> LoomScreenContract {
            try LoomScreenContract(LoomCompiler.compile("on dismiss() { }\n" + body, libraries: LoomLibraries(), trust: .user))
        }
        let primary = #"Button { Text("A") }.onTap { emit("primary") }"#
        let handled = try screen(primary)
        XCTAssertTrue(try handled.accepts(screen(#"VStack { \#(primary) Button { Text("Cancel") }.onTap { emit("dismiss") } }"#)))
        XCTAssertFalse(try handled.accepts(screen(#"Button { Text("A") }.onTap { emit("primary"); emit("other") }"#)))
    }
}
