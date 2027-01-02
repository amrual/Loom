import Foundation
import XCTest
@testable import LoomCompiler
import LoomCore

final class FileModuleCacheTests: XCTestCase {
    func testRequirementsNameAnAccountOrStateSlots() throws {
        let document = try LoomCompiler.compile("requires account, peerId\nstate peerId = nil\nText(\"Gift\")")
        let header = LoomScreenHeader(id: "gift", meta: document.meta)
        XCTAssertTrue(header.requiresAccount)
        XCTAssertTrue(header.isSatisfied(hasAccount: true, state: ["peerId": "1"]))
        XCTAssertFalse(header.isSatisfied(hasAccount: false, state: ["peerId": "1"]))
        XCTAssertFalse(header.isSatisfied(hasAccount: true, state: ["peerId": .null]))
        XCTAssertFalse(header.isSatisfied(hasAccount: true, state: [:]))
    }

    func testMetaThatReadsStateIsEvaluatedFromTheOpeningArguments() throws {
        let source = """
            state kind = "greeting"
            func screen(name) = "business." + name
            meta analytics = screen(kind)
            meta button = kind == "away" ? l10n("Away") : nil
            meta width = 340
            on primary() { kind = "done" }
            Text(kind)
            """
        let document = try LoomCompiler.compile(source)
        XCTAssertEqual(document.meta["analytics"], "business.greeting")
        XCTAssertEqual(document.meta["width"], 340)
        for document in [document, try Document(data: document.encoded())] {
            XCTAssertEqual(document.openingMeta(state: [:]), ["analytics": "business.greeting", "button": .null])
            XCTAssertEqual(document.openingMeta(state: ["kind": "away"], environment: DefaultEnvironment(strings: ["Away": "Send"])), ["analytics": "business.away", "button": "Send"])
        }
        XCTAssertEqual(try LoomCompiler.compile("meta width = 340\nText(\"\")").openingMeta(state: [:]), [:])
        XCTAssertThrowsError(try LoomCompiler.compile("meta width = missing\nText(\"\")"))
    }
}
