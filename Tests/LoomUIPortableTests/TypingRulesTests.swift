#if LOOM_PORTABLE
import Foundation
@testable import LoomUI
import XCTest

final class TypingRulesTests: XCTestCase {
    private func applied(_ kinds: LoomTextCheckingSession.SubstitutionKinds, _ text: String, _ languages: [String] = ["en"]) -> String {
        let result = NSMutableString(string: text)
        let found = LoomTypingRules.substitutions(kinds, in: text as NSString, range: NSRange(location: 0, length: result.length), languages: languages)
        for change in found.sorted(by: { $0.range.location > $1.range.location }) { result.replaceCharacters(in: change.range, with: change.replacement) }
        return result as String
    }

    private func typed(_ kinds: LoomTextCheckingSession.SubstitutionKinds, _ text: String, _ languages: [String] = ["en"]) -> String {
        let result = NSMutableString(string: "")
        for letter in text.map(String.init) {
            result.append(letter)
            let caret = result.length, found = LoomTypingRules.substitutions(kinds, in: result, range: NSRange(location: 0, length: caret), languages: languages)
            for change in LoomTextEditor.planSubstitutions(found, caret: caret, typedLength: (letter as NSString).length) {
                result.replaceCharacters(in: change.range, with: change.replacement)
            }
        }
        return result as String
    }

    func testQuotesFollowTheLanguageOfTheText() {
        for change in [applied, typed] {
            XCTAssertEqual(change(.quote, "Он сказал \"да\"", ["en"]), "Он сказал «да»")
            XCTAssertEqual(change(.quote, "«Фильм \"Дом\"»", ["ru"]), "«Фильм „Дом“»")
            XCTAssertEqual(change(.quote, "\"Фильм \"Дом\" и 'Лес'\", \"да\"", ["ru"]), "«Фильм „Дом“ и „Лес“», «да»")
            XCTAssertEqual(change(.quote, "Sie sagt \"ja 'nein' ja\"", ["de"]), "Sie sagt „ja ‚nein‘ ja“")
            XCTAssertEqual(change(.quote, "Sie sagt \"ja\"", ["de"]), "Sie sagt „ja“")
            XCTAssertEqual(change(.quote, "Sie sagt \"ja\"", ["ru", "de"]), "Sie sagt „ja“")
            XCTAssertEqual(change(.quote, "She says \"yes\"", ["ru"]), "She says “yes”")
        }
    }

    func testOnlyTheAskedRangeAndKindsChange() {
        let text = "\"a\" -- \"b\"" as NSString
        let tail = LoomTypingRules.substitutions(.quote, in: text, range: NSRange(location: 7, length: 3), languages: ["en"])
        XCTAssertEqual(tail.map(\.range.location), [7, 9])
        XCTAssertEqual(tail.map(\.replacement), ["“", "”"])
        XCTAssertEqual(LoomTypingRules.substitutions([.correction, .replacement], in: text, range: NSRange(location: 0, length: 10), languages: ["en"]), [])
        XCTAssertEqual(LoomTypingRules.substitutions([.quote, .dash], in: "", range: NSRange(location: 0, length: 0), languages: ["en"]), [])
    }
}
#endif
