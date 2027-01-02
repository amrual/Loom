import LoomCompiler
@testable import LoomCore
@testable import LoomUI
import XCTest

final class HostedFieldEditingTests: XCTestCase {
    private func make(_ source: String) throws -> (LoomLayoutSession, Element) {
        let session = LoomLayoutSession(document: try LoomCompiler.compile(source), measurer: ZeroTextMeasurer(), trust: .app, visibleRowsOnly: true)
        XCTAssertEqual(session.runtime.root.kind, .textField)
        return (session, session.runtime.root)
    }

    func testBoundEditRunsChangeOnceAndUsesTheTextAfterTheHandler() throws {
        let (session, field) = try make("""
        state draft = ""
        state changes = 0
        TextField("Title", text: $draft).onChange { changes += 1; draft = newValue + "!" }
        """)
        LoomNativeControlChange.apply(.string("Hi"), to: field, in: session.runtime) { _ in [] }
        XCTAssertEqual(session.runtime.value(of: "changes"), .int(1))
        XCTAssertEqual(session.runtime.value(of: "draft"), .string("Hi!"))
    }

    func testUnboundChangeAndSecretEditUseSeparateRoutes() throws {
        let (session, field) = try make("""
        state seen = ""
        TextField("Search").onChange { seen = newValue }
        """)
        LoomNativeControlChange.apply(.string("abc"), to: field, in: session.runtime) { _ in [] }
        XCTAssertEqual(session.runtime.value(of: "seen"), .string("abc"))
        field.storedStyle.secretField = "password"
        LoomNativeControlChange.apply(.string("private"), to: field, in: session.runtime) { _ in [] }
        XCTAssertEqual(session.runtime.value(of: "seen"), .record(["length": .int(7), "kind": .string("type")]))
    }
}
