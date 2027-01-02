import Foundation
@testable import LoomUI
import XCTest

final class TextCheckingCommandTests: XCTestCase {
    private let toggles: [String: ReferenceWritableKeyPath<LoomTextEditor, Bool>] = [
        "toggleContinuousSpellChecking:": \.isContinuousSpellCheckingEnabled,
        "toggleGrammarChecking:": \.isGrammarCheckingEnabled,
        "toggleAutomaticSpellingCorrection:": \.isAutomaticSpellingCorrectionEnabled,
        "toggleAutomaticQuoteSubstitution:": \.isAutomaticQuoteSubstitutionEnabled,
        "toggleAutomaticDashSubstitution:": \.isAutomaticDashSubstitutionEnabled,
        "toggleAutomaticTextReplacement:": \.isAutomaticTextReplacementEnabled,
        "toggleSmartInsertDelete:": \.smartInsertDeleteEnabled,
        "toggleAutomaticLinkDetection:": \.isAutomaticLinkDetectionEnabled,
        "toggleAutomaticDataDetection:": \.isAutomaticDataDetectionEnabled,
    ]

    func testEveryToggleIsACommandThatIsAlwaysAllowed() throws {
        let editor = GridEditor()
        editor.isEditable = false
        XCTAssertEqual(toggles.count, 9)
        for (name, key) in toggles {
            let before = editor.validation(name)
            XCTAssertEqual(before.allowed, true, name)
            let state = try XCTUnwrap(before.toggle)
            XCTAssertEqual(state, editor[keyPath: key], name)
            XCTAssertTrue(editor.performAction(name, sender: nil))
            XCTAssertEqual(editor[keyPath: key], !state, name)
            XCTAssertEqual(editor.validation(name).toggle, !state, name)
        }
    }

    func testCheckingNeedsTextAndChangingNeedsAnEditableField() {
        let empty = GridEditor(), readOnly = GridEditor("a")
        readOnly.isEditable = false
        for name in ["checkSpelling:", "showGuessPanel:"] {
            XCTAssertEqual(empty.validation(name).allowed, false, name)
            XCTAssertEqual(readOnly.validation(name).allowed, true, name)
        }
        for name in ["ignoreSpelling:", "learnSpelling:", "changeSpelling:"] {
            XCTAssertEqual(readOnly.validation(name).allowed, false, name)
            XCTAssertEqual(empty.validation(name).allowed, true, name)
        }
    }

    func testOtherCommandsHaveNoCheckingSetting() {
        for name in ["uppercaseWord:", "startSpeaking:", "checkSpelling", "togglecontinuousSpellChecking:", ""] {
            XCTAssertNil(LoomTextEditor.checkingSetting(name), name)
        }
    }

    func testTheMenuIncludesEveryCheckingAction() {
        func actions(_ items: [TextEditorMenuItem]) -> [String] {
            items.flatMap { item -> [String] in
                switch item {
                case let .command(_, action), let .choice(_, action, _): return [action]
                case let .submenu(_, _, items): return actions(items)
                case .separator, .share, .note: return []
                }
            }
        }
        var menu = TextEditorMenu()
        menu.misspelling = .init(range: NSRange(location: 0, length: 3), word: "teh", guesses: ["the"])
        let expected = Set(toggles.keys).union(["checkSpelling:", "showGuessPanel:", "ignoreSpelling:", "learnSpelling:"])
        XCTAssertTrue(expected.isSubset(of: actions(menu.items)))
    }

    func testAGuessAppliesOnlyWhileItsWordIsStillThere() {
        let choice = TextEditorSpellingChoice(range: NSRange(location: 4, length: 3), word: "teh", replacement: "the")
        XCTAssertTrue(choice.applies(to: "and teh end"))
        XCTAssertFalse(choice.applies(to: "and the end"))
        XCTAssertFalse(choice.applies(to: "and te"))
        XCTAssertFalse(choice.applies(to: ""))
    }
}
