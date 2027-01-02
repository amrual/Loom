import AppKit
import LoomCore
@testable import LoomUI
import XCTest

final class TextKitEditorCheckingTests: XCTestCase {
    func testNativeSpellingChoicesKeepTheOriginalWordAndRange() {
        let editor = LoomTextKitEditor()
        editor.textCheckingMenuTitles.noGuesses = "No Guesses"
        editor.textCheckingMenuTitles.ignoreSpelling = "Ignore"
        editor.textCheckingMenuTitles.learnSpelling = "Learn"
        let range = NSRange(location: 4, length: 3)
        let lookup = TextEditorSpellingChoice(range: range, word: "cat", replacement: nil)
        func items(_ guesses: [String]) -> [NSMenuItem] {
            let menu = NSMenu()
            let word = LoomMisspelling(range: range, word: "teh", guesses: guesses)
            LoomTextKitEditor.addItems(to: menu, target: editor, misspelling: word, lookup: lookup)
            return menu.items
        }
        let menu = items(["the", "ten"])
        XCTAssertEqual(menu.prefix(6).map(\.title), ["the", "ten", "", "Ignore", "Learn", ""])
        XCTAssertEqual(menu[1].representedObject as? TextEditorSpellingChoice, .init(range: range, word: "teh", replacement: "ten"))
        XCTAssertEqual(menu[3].representedObject as? TextEditorSpellingChoice, .init(range: range, word: "teh", replacement: nil))
        XCTAssertEqual(menu[6].representedObject as? TextEditorSpellingChoice, lookup)
        XCTAssertEqual(menu[6].title, LoomTextKitEditor.lookUpTitle("cat"))
        let empty = items([])
        XCTAssertEqual(empty.prefix(4).map(\.title), ["No Guesses", "", "Ignore", "Learn"])
        XCTAssertFalse(empty[0].isEnabled)
        XCTAssertEqual(items((0..<20).map(String.init)).firstIndex(where: \.isSeparatorItem), TextEditorMenuPolicy.maxSpellingGuesses)
    }

    private let notFound = NSRange(location: NSNotFound, length: 0)

    private func makeEditor() -> (editor: LoomTextKitEditor, view: LoomMacPageView, window: NSWindow) { textKitEditor(CGSize(width: 300, height: 120), inset: CGSize(width: 6, height: 4)) }

    private func fakeChecker(misspelled: Set<String> = [], corrections: [String: String] = [:], quotes: [String: String] = [:], dashes: Bool = false)
        -> (String, NSRange, NSTextCheckingTypes, Int) -> [NSTextCheckingResult] {
        return { text, range, types, _ in
            let string = text as NSString
            var results: [NSTextCheckingResult] = []
            string.enumerateSubstrings(in: range, options: .byWords) { word, wordRange, _, _ in
                guard let word else { return }
                if types & NSTextCheckingResult.CheckingType.spelling.rawValue != 0, misspelled.contains(word) {
                    results.append(.spellCheckingResult(range: wordRange))
                }
                if types & NSTextCheckingResult.CheckingType.correction.rawValue != 0, let fixed = corrections[word] {
                    results.append(.correctionCheckingResult(range: wordRange, replacementString: fixed))
                }
            }
            if types & NSTextCheckingResult.CheckingType.quote.rawValue != 0 {
                for index in range.location..<NSMaxRange(range) {
                    let character = string.substring(with: NSRange(location: index, length: 1))
                    if let curly = quotes[character] { results.append(.quoteCheckingResult(range: NSRange(location: index, length: 1), replacementString: curly)) }
                }
            }
            if dashes, types & NSTextCheckingResult.CheckingType.dash.rawValue != 0 {
                let found = string.range(of: "--", options: [], range: range)
                if found.location != NSNotFound { results.append(.dashCheckingResult(range: found, replacementString: "\u{2014}")) }
            }
            return results
        }
    }

    private func type(_ text: String, into view: LoomMacPageView) {
        for character in text { view.insertText(String(character), replacementRange: notFound) }
    }

    func testContinuousCheckingFlagsAWordOnceTheCaretLeavesIt() {
        let (editor, view, _) = makeEditor()
        editor.textChecker = fakeChecker(misspelled: ["qwzx"])
        editor.isContinuousSpellCheckingEnabled = true
        type("a qwzx", into: view)
        XCTAssertNil(editor.spellingMark(at: 3))
        type(" ", into: view)
        XCTAssertEqual(editor.spellingMark(at: 3), .spelling)
        XCTAssertNil(editor.spellingMark(at: 0))
        view.doCommand(by: #selector(NSResponder.moveToBeginningOfDocument(_:)))
        type("b", into: view)
        XCTAssertEqual(editor.spellingMark(at: 4), .spelling)
        editor.isContinuousSpellCheckingEnabled = false
        XCTAssertNil(editor.spellingMark(at: 4))
    }

    func testCaretMoveFlagsTheSkippedWord() {
        let (editor, view, _) = makeEditor()
        editor.textChecker = fakeChecker(misspelled: ["qwzx"])
        editor.isContinuousSpellCheckingEnabled = true
        type("qwzx", into: view)
        XCTAssertNil(editor.spellingMark(at: 1))
        view.doCommand(by: #selector(NSResponder.moveToBeginningOfDocument(_:)))
        XCTAssertNil(editor.spellingMark(at: 1))
        view.doCommand(by: #selector(NSResponder.moveToEndOfDocument(_:)))
        view.insertText(" ok", replacementRange: notFound)
        XCTAssertEqual(editor.spellingMark(at: 1), .spelling)
    }

    func testSystemSpellCheckerFlagsNonsense() {
        let (editor, _, _) = makeEditor()
        editor.setAttributedText(NSAttributedString(string: "This qzxwvkjq word", attributes: [.font: NSFont.systemFont(ofSize: 15)]))
        editor.isContinuousSpellCheckingEnabled = true
        XCTAssertEqual(editor.spellingMark(at: 6), .spelling)
        XCTAssertNil(editor.spellingMark(at: 1))
    }

    func testMisspellingUnderlineIsDrawn() throws {
        let (editor, view, _) = makeEditor()
        editor.textChecker = fakeChecker(misspelled: ["qwzx"])
        editor.setAttributedText(NSAttributedString(string: "qwzx ok", attributes: [.font: NSFont.systemFont(ofSize: 15), .foregroundColor: NSColor.black]))
        let word = try XCTUnwrap(editor.rect(for: NSRange(location: 0, length: 4))).rect
        let before = try reddish(in: view, rect: word)
        editor.isContinuousSpellCheckingEnabled = true
        let after = try reddish(in: view, rect: word)
        XCTAssertEqual(before, 0)
        XCTAssertGreaterThan(after, 3)
    }

    private func reddish(in view: LoomMacPageView, rect: CGRect) throws -> Int {
        let image = try XCTUnwrap(view.bitmapImageRepForCachingDisplay(in: view.bounds))
        view.cacheDisplay(in: view.bounds, to: image)
        let scale = CGFloat(image.pixelsWide) / view.bounds.width
        var count = 0
        for y in Int(rect.minY * scale)..<Int((rect.maxY + 4) * scale) {
            for x in Int(rect.minX * scale)..<Int(rect.maxX * scale) {
                guard let pixel = image.colorAt(x: x, y: y)?.usingColorSpace(.sRGB), pixel.alphaComponent > 0.3 else { continue }
                if pixel.redComponent > 0.6, pixel.greenComponent < 0.5, pixel.blueComponent < 0.5 { count += 1 }
            }
        }
        return count
    }

    func testAutocorrectionAppliesAtAWordBoundaryAndUndoesSeparately() {
        let (editor, view, _) = makeEditor()
        editor.textChecker = fakeChecker(corrections: ["teh": "the"])
        editor.isAutomaticSpellingCorrectionEnabled = true
        type("teh", into: view)
        XCTAssertEqual(editor.string, "teh")
        type(" ", into: view)
        XCTAssertEqual(editor.string, "the ")
        XCTAssertEqual(view.selectedRange(), NSRange(location: 4, length: 0))
        view.undo(nil)
        XCTAssertEqual(editor.string, "teh ")
        editor.isAutomaticSpellingCorrectionEnabled = false
        type("teh ", into: view)
        XCTAssertEqual(editor.string, "teh teh ")
    }

    func testSmartQuotesAndDashes() {
        let (editor, view, _) = makeEditor()
        editor.textChecker = fakeChecker(quotes: ["\"": "\u{201C}"], dashes: true)
        editor.isAutomaticQuoteSubstitutionEnabled = true
        type("say \"", into: view)
        XCTAssertEqual(editor.string, "say \u{201C}")
        XCTAssertEqual(view.selectedRange(), NSRange(location: 5, length: 0))
        editor.isAutomaticDashSubstitutionEnabled = true
        type("a--", into: view)
        XCTAssertEqual(editor.string, "say \u{201C}a\u{2014}")
        XCTAssertEqual(view.selectedRange(), NSRange(location: 7, length: 0))
    }

    func testContextMenuOffersGuessesAndToggles() throws {
        let (editor, view, window) = makeEditor()
        editor.textChecker = fakeChecker(misspelled: ["qwzx"])
        editor.spellingGuesses = { _, _, _ in ["quiz", "quick"] }
        editor.setAttributedText(NSAttributedString(string: "qwzx ok", attributes: [.font: NSFont.systemFont(ofSize: 15)]))
        editor.isContinuousSpellCheckingEnabled = true
        let word = try XCTUnwrap(editor.rect(for: NSRange(location: 0, length: 4))).rect
        let event = try XCTUnwrap(NSEvent.mouseEvent(with: .rightMouseDown, location: view.convert(NSPoint(x: word.midX, y: word.midY), to: nil), modifierFlags: [],
                                                     timestamp: 0, windowNumber: window.windowNumber, context: nil, eventNumber: 0, clickCount: 1, pressure: 1))
        let menu = try XCTUnwrap(view.menu(for: event))
        XCTAssertEqual(Array(menu.items.prefix(5).map(\.title)), ["quiz", "quick", "", "Ignore Spelling", "Learn Spelling"])
        let spelling = try XCTUnwrap(menu.submenuItem(containing: "showGuessPanel:")?.submenu)
        XCTAssertEqual(spelling.items.first { $0.action == NSSelectorFromString("toggleContinuousSpellChecking:") }?.state, .on)
        let substitutions = try XCTUnwrap(menu.submenuItem(containing: "replaceQuotesInSelection:")?.submenu)
        let toggles = ["toggleAutomaticQuoteSubstitution:", "toggleAutomaticDashSubstitution:", "toggleAutomaticTextReplacement:"].map(NSSelectorFromString)
        XCTAssertEqual(substitutions.items.filter { toggles.contains($0.action ?? #selector(NSObject.copy)) }.map(\.state), [.off, .off, .off])
        let guess = menu.items[0]
        _ = (guess.target as? NSObject)?.perform(guess.action, with: guess)
        XCTAssertEqual(editor.string, "quiz ok")
        XCTAssertNil(editor.spellingMark(at: 1))

        let toggle = NSMenuItem(title: "", action: NSSelectorFromString("toggleAutomaticQuoteSubstitution:"), keyEquivalent: "")
        XCTAssertTrue(view.validateUserInterfaceItem(toggle))
        XCTAssertEqual(toggle.state, .off)
        XCTAssertTrue(editor.performCommand(NSSelectorFromString("toggleAutomaticQuoteSubstitution:"), sender: nil))
        XCTAssertTrue(editor.isAutomaticQuoteSubstitutionEnabled)
        XCTAssertTrue(view.validateUserInterfaceItem(toggle))
        XCTAssertEqual(toggle.state, .on)
    }

    func testCheckSpellingSelectsTheNextMisspelling() {
        let (editor, _, _) = makeEditor()
        editor.textChecker = fakeChecker(misspelled: ["qwzx", "zzqx"])
        editor.setAttributedText(NSAttributedString(string: "qwzx ok zzqx"))
        editor.select(NSRange(location: 0, length: 0))
        XCTAssertTrue(editor.performCommand(NSSelectorFromString("checkSpelling:"), sender: nil))
        XCTAssertEqual(editor.selection, NSRange(location: 0, length: 4))
        XCTAssertTrue(editor.performCommand(NSSelectorFromString("checkSpelling:"), sender: nil))
        XCTAssertEqual(editor.selection, NSRange(location: 8, length: 4))
    }
}
