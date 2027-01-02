import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class UserPreludeDocumentsTests: XCTestCase {
    private typealias Prelude = LoomUserPrelude

    private func document() throws -> Document { try LoomCompiler.compile("Text(\"a\")") }

    func testAVerdictHoldsForTheSameDocumentAndTheSameRules() throws {
        let bundled = try LoomCompiler.compile("state on = false\nText(\"a\")"), other = try document()
        let verdict = Prelude.Verdict(bundled: bundled.identityToken, trust: .app, states: 1, refusesSensitive: true, checksSkin: false, problem: nil)
        XCTAssertTrue(verdict.matches(bundled, trust: .app, refusesSensitive: true, checksSkin: false))
        XCTAssertFalse(verdict.matches(other, trust: .app, refusesSensitive: true, checksSkin: false))
        XCTAssertFalse(verdict.matches(bundled, trust: .user, refusesSensitive: true, checksSkin: false))
        XCTAssertFalse(verdict.matches(bundled, trust: .app, refusesSensitive: false, checksSkin: false))
        XCTAssertFalse(verdict.matches(bundled, trust: .app, refusesSensitive: true, checksSkin: true))
        let counted = Prelude.Verdict(bundled: bundled.identityToken, trust: .app, states: 2, refusesSensitive: true, checksSkin: false, problem: nil)
        XCTAssertFalse(counted.matches(bundled, trust: .app, refusesSensitive: true, checksSkin: false))
    }
}
