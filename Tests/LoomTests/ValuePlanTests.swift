import LoomCompiler
import LoomCore
import XCTest

final class ValuePlanTests: XCTestCase {
    func testRowPlanRequiresTheDeclaredInputName() throws {
        let document = try LoomCompiler.compile("""
        state metrics = nil
        func measure(m) = ["height": reduce(m.lines, m.inset * 2, (total, line) => total + line)]
        VStack {
            let result = measure(metrics)
            Spacer().frame(height: result.height)
        }
        """)
        _ = try XCTUnwrap(LoomValuePlan(document: document, input: "metrics"))
        XCTAssertNil(LoomValuePlan(document: document, input: "other"))
    }
}
