import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

final class SecretCounterTests: XCTestCase {
    private func counter(_ source: String, _ check: (LoomTestPage, Element, TextSystem) throws -> Void) throws {
        let runtime = LoomTestPage(document: try LoomCompiler.compile(source), trust: .app)
        try withExtendedLifetime(runtime) { try check(runtime, XCTUnwrap(runtime.root), TextSystem(theme: .light)) }
    }

    private func shown(_ e: Element, _ system: TextSystem) -> String { system.counterBox(e).string as String }

    func testACounterShowsTheTextOfTheHost() throws {
        try counter(#"Text("own").secretText("code", format: "No. %@").counter()"#) { _, e, system in
            XCTAssertEqual(shown(e, system), "")
            XCTAssertTrue(system.setSecretText("1234", for: "code"))
            let first = system.counterBox(e)
            XCTAssertEqual(shown(e, system), "No. 1234")
            XCTAssertGreaterThan(system.measureText(e, maxWidth: 400).width, 0)
            XCTAssertTrue(system.setSecretText("1734", for: "code"))
            XCTAssertEqual(shown(e, system), "No. 1734")
            XCTAssertFalse(system.counterBox(e) === first)
            XCTAssertTrue(system.setSecretText(nil, for: "code"))
            XCTAssertEqual(shown(e, system), "")
        }
    }

    func testOnlyTheLineOfASecretIsMarkedAsSecret() throws {
        try counter(#"Text("1234").secretText("code").counter()"#) { _, e, system in
            XCTAssertTrue(system.setSecretText("1234", for: "code"))
            XCTAssertTrue(system.counterBox(e).key.secret)
        }
        try counter(#"Text("1234").counter()"#) { _, e, system in
            XCTAssertEqual(shown(e, system), "1234")
            XCTAssertFalse(system.counterBox(e).key.secret)
        }
    }

    func testTheLineOfASecretStaysOutOfTheSharedCache() throws {
        for slot in ["code", ""] {
            try counter("Text(\"1234\").secretText(\"\(slot)\").counter()") { _, e, system in
                XCTAssertTrue(system.setSecretText("1234", for: "code"))
                let line = system.counterBox(e).key
                XCTAssertEqual(line.text, "1234")
                XCTAssertEqual(system.cached(line, width: .greatestFiniteMagnitude) != nil, slot.isEmpty)
            }
        }
    }

    func testAPrivateCounterTakesTheMarkOfOtherTexts() throws {
        try counter(#"Text("4711").secure().counter()"#) { _, e, system in
            let line = system.counterBox(e).key
            XCTAssertTrue(line.secret)
            XCTAssertNil(system.cached(line, width: .greatestFiniteMagnitude))
        }
    }

    func testTheSizeAndTheBaselineOfASecretCounterComeFromOneLine() throws {
        try counter(#"Text("").secretText("code").counter()"#) { _, e, system in
            XCTAssertTrue(system.setSecretText("1234", for: "code"))
            XCTAssertNil(system.firstBaseline(e))
            let shaped = system.layouts
            XCTAssertGreaterThan(system.measureText(e, maxWidth: 400).width, 0)
            XCTAssertGreaterThan(try XCTUnwrap(system.firstBaseline(e)), 0)
            _ = system.measureText(e, maxWidth: 200)
            XCTAssertEqual(system.layouts, shaped + 1)
        }
    }

    func testACounterHasDigitsOfOneWidthUnlessAllItsLettersAre() throws {
        for (look, digits) in [("", true), (".monospaced(false)", true), (".monospaced()", false)] {
            try counter("Text(\"1234\")\(look).counter()") { _, e, system in
                XCTAssertEqual(system.counterBox(e).key.font.digits == true, digits, look)
            }
        }
    }

    func testACounterThatTurnsIntoASecretAndBackDoesNotReuseItsLine() throws {
        for secret in ["1234", "1734"] {
            try counter("state slot = \"\"\nText(\"1234\").secretText(slot).counter()") { runtime, e, system in
                XCTAssertTrue(system.setSecretText(secret, for: "code"))
                for slot in ["", "code", ""] {
                    runtime.set("slot", .string(slot))
                    runtime.flush()
                    XCTAssertEqual(shown(e, system), slot.isEmpty ? "1234" : secret)
                    XCTAssertEqual(system.counterBox(e).key.secret, !slot.isEmpty, slot)
                }
            }
        }
    }
}
