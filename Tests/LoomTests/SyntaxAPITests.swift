import XCTest
@testable import LoomCompiler

final class SyntaxAPITests: XCTestCase {
    func testRecoveredInterpolationsKeepTheirUTF16Ranges() {
        for newline in ["\n", "\r\n"] {
            let first = "\"🌙\" ¿" + newline
            let second = #""\(n)" // tail"# + newline
            let tokens = LoomSyntax.tokens(first + second + "\"\u{1}\"")
            let start = first.utf16.count
            XCTAssertEqual(tokens.map(\.kind), [.string, .interpolation, .comment, .interpolation])
            XCTAssertEqual(tokens.map(\.range), [
                NSRange(location: 0, length: 4), NSRange(location: start, length: 6),
                NSRange(location: start + 7, length: 7), NSRange(location: start + second.utf16.count, length: 3)
            ])
        }
    }

    func testDiagnosticsFindNamesAfterStringsThatBeginWithAModifier() throws {
        for line in [#"Text(join(["🏻", "🏼", "🏽"], missing))"#, "Text(\"\\(1)\u{FE0F}\u{20E3}\").id(missing)"] {
            let source = "VStack {\n\(line)\n}"
            let diagnostic = try XCTUnwrap(LoomSyntax.diagnose(source, prelude: nil))
            let expected = (source as NSString).range(of: "missing")
            XCTAssertEqual(diagnostic.range, expected, line)
            XCTAssertEqual(LoomSyntax.diagnosticRanges(source, locations: [(1, 1), (diagnostic.line, diagnostic.column)]).last, expected, line)
        }
    }
}
