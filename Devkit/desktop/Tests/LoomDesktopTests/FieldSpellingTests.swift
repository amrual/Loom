@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
@testable import LoomSpelling

final class FieldSpellingTests: DesktopTextTestCase {
    private var width: CGFloat = 400
    private var heard = Heard()
    override var size: CGSize { CGSize(width: width, height: 560) }

    override func tearDown() {
        Screen.speller = nil
        super.tearDown()
    }

    private func checker() throws -> LoomSpellingChecker {
        let speller = try dictionaryChecker(affixes: "SET UTF-8\nTRY aehlorstw\nSFX S Y 1\nSFX S 0 s .\n", words: "3\nhello\nworld/S\nthe\n")
        heard = Heard()
        speller.heard = { [heard] in heard.add($0) }
        return speller
    }

    private func open(_ modifiers: String = ".lineLimit(5)", speller: LoomSpellingChecker? = nil, width: String = "width: 400, ") throws -> (Screen, TypedField) {
        Desktop.installSpeller(try speller ?? checker())
        let source = "state text = \"\"\nVStack { TextField(\"Message\", text: $text).id(\"name\")\(modifiers).frame(\(width)height: 90); TextField(\"Other\").id(\"other\") }"
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
        screen.painter.keyWindow = { true }
        draw(screen)
        XCTAssertTrue(screen.focus(on: "name"))
        draw(screen)
        return (screen, try XCTUnwrap(screen.typing))
    }

    private func draw(_ screen: Screen) { screen.frame(size, scale: 1, time: 0) }

    private func type(_ text: String, _ screen: Screen, _ field: TypedField) {
        for letter in text {
            screen.edit(0, session: field.session, range: nil, text: String(letter), selected: nil)
            draw(screen)
        }
    }

    private func press(_ screen: Screen, _ field: TypedField, at offset: Int) throws {
        Screen.speller?.answersAtOnce = false
        let caret = try XCTUnwrap(screen.caret(field.session, offset..<offset))
        screen.click(CGPoint(x: caret.minX + 1, y: caret.midY), button: 1)
    }

    private func awaitMenu(_ screen: Screen) {
        let end = Date(timeIntervalSinceNow: 10)
        repeat {
            Thread.sleep(forTimeInterval: 0.001)
            draw(screen)
        } while screen.openMenu?.isReady == false && Date() < end
    }

    private func menu(_ screen: Screen, _ field: TypedField, at offset: Int) throws -> PageMenu {
        try press(screen, field, at: offset)
        awaitMenu(screen)
        return try XCTUnwrap(screen.openMenu)
    }

    func testAQuietFrameDoesNotAskThePageWhatItShows() throws {
        let (screen, field) = try open()
        screen.paste(String(repeating: "hello wrold ", count: 5_000))
        for _ in 0..<12 { draw(screen) }
        let spelled = try XCTUnwrap(field.spelled), asked = spelled.queries
        XCTAssertTrue(spelled.isPending)
        for _ in 0..<12 { draw(screen) }
        XCTAssertEqual(field.spelled?.queries, asked)
    }

    private func assertVisibleWordsAreChecked(_ screen: Screen, _ field: TypedField, _ step: String, wrong most: Int = 2, line: UInt = #line) throws {
        draw(screen)
        for _ in 0..<8 where field.spelled?.waits == true { draw(screen) }
        let seen = try XCTUnwrap(field.spelled, line: line).seen, all = misspellings(in: field.edit.text).filter { $0.overlaps(seen) }
        XCTAssertEqual(field.marks.filter { $0.overlaps(seen) }, all, step, line: line)
        XCTAssertGreaterThan(all.count, most, step, line: line)
        XCTAssertLessThan(seen.count, 2_000, step, line: line)
        XCTAssertGreaterThan(screen.painter.wake ?? .infinity, 0.1, step, line: line)
    }

    func testOnlyTheVisibleLinesOfALongTextAreChecked() throws {
        for part in ["hello wrold ", "hello wrold teh\n", "привет wrold 👍 "] {
            let (screen, field) = try open()
            screen.paste(String(repeating: part, count: 5_000))
            draw(screen)
            try assertVisibleWordsAreChecked(screen, field, "paste")
            for share in [0, 0.5, 0.501, 1, 0.25] {
                let place = Int(Double(field.edit.length) * share)
                field.select(place..<place)
                draw(screen)
                try assertVisibleWordsAreChecked(screen, field, "scroll to \(share)")
            }
            XCTAssertLessThan(field.marks.count, 1_000)
            XCTAssertTrue(try XCTUnwrap(field.spelled).isPending)
        }
    }

    func testVisibleMarksFollowChangesOutsideTheVisibleLines() throws {
        let (screen, field) = try open(".lineLimit(5).fillWidth()", width: "")
        screen.paste(String(repeating: "hello wrold teh the ", count: 2_000))
        draw(screen)
        func look(_ step: String, line: UInt = #line) throws {
            draw(screen)
            field.select(20_000..<20_000)
            draw(screen)
            try assertVisibleWordsAreChecked(screen, field, step, line: line)
            XCTAssertGreaterThan(try XCTUnwrap(field.spelled).seen.lowerBound, 1_000, step, line: line)
        }
        try look("scroll")
        for (text, range) in [("wrold, teh", 0..<0), ("", 30..<4_011), ("\n\nhelo\n", 100..<100), ("the", 7..<9)] {
            screen.edit(0, session: field.session, range: range, text: text, selected: nil)
            try look("replace \(range)")
        }
        for _ in 0..<4 {
            screen.key("z", modifiers: 18)
            try look("undo")
        }
        screen.key("z", modifiers: 19)
        try look("redo")
        for width in [150.0, 220, 400] {
            self.width = width
            try look("width \(width)")
            XCTAssertEqual(try Double(XCTUnwrap(field.element).frame.width), width)
        }
        let speller = try XCTUnwrap(Screen.speller)
        speller.ignore("teh")
        draw(screen)
        let seen = try XCTUnwrap(field.spelled).seen
        XCTAssertEqual(Set(field.marks.filter { $0.overlaps(seen) }.map { field.edit[$0] }), ["wrold"])
        speller.learn("wrold")
        draw(screen)
        XCTAssertFalse(field.marks.contains { $0.overlaps(seen) })
    }

    func testWithoutADictionaryAPastedTextAsksForNoFrames() throws {
        let (screen, field) = try open(speller: dictionaryChecker(affixes: "SET UTF-8\n", words: "1\nпривет\n", language: "ru_RU"))
        screen.paste(String(repeating: "hello wrold ", count: 5_000))
        for _ in 0..<3 { draw(screen) }
        XCTAssertFalse(try XCTUnwrap(field.spelled).waits)
        XCTAssertGreaterThan(screen.painter.wake ?? .infinity, 0.1)
        XCTAssertEqual(field.marks, [])
    }

    func testAnEmptyFieldWithALongHintIsDrawn() throws {
        Screen.speller = try checker()
        let hint = String(repeating: "a hint of many lines ", count: 20)
        let source = "state text = \"\"\nVStack { TextField(\"\(hint)\", text: $text).id(\"name\").lineLimit(40).frame(width: 120, height: 40) }"
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:])
        draw(screen)
        XCTAssertTrue(screen.focus(on: "name"))
        draw(screen)
        let field = try XCTUnwrap(screen.typing), tall = try Screen(document: LoomCompiler.compile(source.replacingOccurrences(of: ", height: 40", with: "")), title: "", size: size, state: [:])
        draw(tall)
        XCTAssertGreaterThan(try XCTUnwrap(tall.element(withId: "name")).frame.height, 8 * 16 + 12)
        XCTAssertEqual(try XCTUnwrap(field.spelled).seen, 0..<0)
        var frames = 0
        Screen.speller?.onChange = { frames += 1 }
        type("wrold ", screen, field)
        for _ in 0..<2 {
            XCTAssertEqual(frames, 1)
            draw(screen)
            XCTAssertEqual(field.marks, [0..<5])
            XCTAssertGreaterThan(screen.painter.wake ?? .infinity, 0.1)
        }
        XCTAssertEqual(frames, 1)
    }

    func testAPrefixAndASuffixOfManyLinesDoNotCountAsText() throws {
        let long = String(repeating: "many words ", count: 40)
        for modifiers in [".prefix(\"\(long)\")", ".suffix(\"\(long)\")"] {
            let (screen, field) = try open(".lineLimit(5)\(modifiers)")
            type("hello wrold ", screen, field)
            for place in [0, 12] {
                field.select(place..<place)
                draw(screen)
                let seen = try XCTUnwrap(field.spelled).seen
                XCTAssertTrue((0...12).contains(seen.lowerBound) && (0...12).contains(seen.upperBound), "\(seen)")
            }
            XCTAssertEqual(field.marks, [6..<11])
        }
    }

    func testComposingAfterAnEmojiKeepsTheCandidateAtTheCaretAndDefersSpelling() throws {
        for (steps, commit) in [(["n", "ni", "nihao"], "你好"), (["に", "にほん", "にほんご", "日本語"], "日本語"), (["ㅎ", "하", "한", "한ㄱ", "한그", "한글"], "한글"), (["´"], "é")] {
            let (screen, field) = try open()
            type("wrold 👍 ", screen, field)
            let start = field.edit.length
            XCTAssertEqual(field.marks, [0..<5])
            for text in steps {
                let length = text.utf16.count, end = start + length
                screen.edit(1, session: field.session, range: nil, text: text, selected: length..<length)
                draw(screen)
                XCTAssertEqual(field.edit.marked, start..<end)
                XCTAssertEqual(field.edit.selection, end..<end)
                let caret = try XCTUnwrap(screen.caret(field.session, end..<end))
                XCTAssertGreaterThan(caret.height, 0)
                XCTAssertEqual(try XCTUnwrap(screen.activeEditor).frame.minX, caret.minX, accuracy: 1)
                XCTAssertEqual(field.marks, [0..<5])
            }
            screen.edit(0, session: field.session, range: nil, text: commit, selected: nil)
            draw(screen)
            XCTAssertNil(field.edit.marked)
            XCTAssertEqual(field.edit.text, "wrold 👍 " + commit)
            type(" teh ", screen, field)
            XCTAssertEqual(field.marks, misspellings(in: field.edit.text))
        }
    }

    func testTheMenuOpensWholeWhenTheGuessesAreFound() throws {
        let (screen, field) = try open()
        type("hello wrold ", screen, field)
        try press(screen, field, at: 8)
        XCTAssertFalse(try XCTUnwrap(screen.openMenu).isReady)
        XCTAssertGreaterThan(screen.accessNodes().filter { $0.role != .menuItem }.count, 0)
        XCTAssertEqual(screen.accessNodes().filter { $0.role == .menuItem }.count, 0)
        screen.edit(0, session: field.session, range: nil, text: "x", selected: nil)
        for key in ["down", "return", "space"] { screen.key(key, modifiers: 0) }
        XCTAssertEqual(field.edit.text, "hello wrold ")
        XCTAssertEqual(screen.openMenu?.isReady, false)
        awaitMenu(screen)
        let menu = try XCTUnwrap(screen.openMenu)
        XCTAssertTrue(menu.isReady)
        XCTAssertNil(menu.selected)
        XCTAssertEqual(menu.rows.first?.command, .guess("world"))
        XCTAssertGreaterThan(screen.accessNodes().filter { $0.role == .menuItem }.count, 5)
        screen.chooseRow(.guess("world"))
        XCTAssertEqual(field.edit.text, "hello world ")
    }

    func testLateGuessesDoNotOpenAClosedMenu() throws {
        let (screen, field) = try open()
        type("hello wrold teh ", screen, field)
        try press(screen, field, at: 8)
        screen.key("escape", modifiers: 0)
        draw(screen)
        XCTAssertNil(screen.openMenu)
        try press(screen, field, at: 14)
        XCTAssertEqual(screen.openMenu?.isReady, false)
        awaitMenu(screen)
        XCTAssertEqual(screen.openMenu?.isReady, true)
        screen.key("escape", modifiers: 0)
        try press(screen, field, at: 8)
        XCTAssertTrue(screen.focus(on: "other"))
        for _ in 0..<20 { awaitMenu(screen) }
        XCTAssertNil(screen.openMenu)
    }

    func testAClosedMenuStopsItsSearch() throws {
        let (screen, field) = try open()
        type("hello wrold ", screen, field)
        try press(screen, field, at: 8)
        screen.key("escape", modifiers: 0)
        draw(screen)
        let asked = heard.texts.count
        for _ in 0..<20 { awaitMenu(screen) }
        XCTAssertEqual(heard.texts.count, asked)
        XCTAssertEqual(try menu(screen, field, at: 8).rows.prefix(2).map(\.command), [.guess("world"), .guess("worlds")])
    }

    func testAGuessIsAppliedOnlyWhileTheWordStandsInItsPlace() throws {
        let (screen, field) = try open()
        type("hello wrold ", screen, field)
        let shown = try menu(screen, field, at: 8)
        screen.key("escape", modifiers: 0)
        draw(screen)
        screen.choose(PageMenu.Choice(command: .guess("world"), range: 0..<5, word: "wrold"), of: shown)
        draw(screen)
        XCTAssertEqual(field.edit.text, "hello wrold ")
        screen.choose(PageMenu.Choice(command: .guess("world"), range: 6..<11, word: "wrold"), of: shown)
        draw(screen)
        XCTAssertEqual(field.edit.text, "hello world ")
    }

    func testAGuessReplacesTheWordInOneStep() throws {
        let (screen, field) = try open()
        type("hello wrold ", screen, field)
        let menu = try menu(screen, field, at: 8)
        XCTAssertEqual(menu.rows.first?.command, .guess("world"))
        XCTAssertEqual(menu.rows.map(\.command).suffix(7), LoomEditCommand.editing[...])
        let row = try XCTUnwrap(menu.rows.first).frame
        XCTAssertEqual(menu.command(at: CGPoint(x: row.midX, y: row.midY)), .guess("world"))
        screen.chooseRow(.guess("world"))
        draw(screen)
        XCTAssertEqual(field.edit.text, "hello world ")
        XCTAssertEqual(field.marks, [])
        screen.key("z", modifiers: 18)
        draw(screen)
        XCTAssertEqual(field.edit.text, "hello wrold ")
        XCTAssertEqual(field.marks, [6..<11])
    }

    func testTheMenuOfAWrongWordIsInTheLanguageOfTheApp() throws {
        let (screen, field) = try open()
        screen.environment.fallback = DefaultEnvironment(strings: ["VoiceOver.Common.Undo": "Отменить", "uRl-iY-unG.title": "Вырезать", "Ruw-6m-B2m.title": "Выделить весь текст этого поля"])
        type("hello wrold ", screen, field)
        let menu = try menu(screen, field, at: 8), words = ["world", "worlds", "Ignore Spelling", "Learn Spelling", "Отменить", "Redo", "Вырезать", "Copy", "Paste", "Delete", "Выделить весь текст этого поля"]
        XCTAssertEqual(screen.accessNodes().map(\.label), words)
        XCTAssertGreaterThan(menu.frame.width, 160)
    }

    func testTheMenuOfASelectedWordOffersCorrections() throws {
        let (screen, field) = try open()
        type("hello wrold ", screen, field)
        field.select(6..<11)
        XCTAssertEqual(try menu(screen, field, at: 8).rows.first?.command, .guess("world"))
    }

    func testIgnoreAndLearnTakeTheMarkAway() throws {
        for command in [LoomEditCommand.ignoreSpelling, .learnSpelling] {
            let (screen, field) = try open()
            type("wrold hello ", screen, field)
            XCTAssertTrue(try menu(screen, field, at: 2).rows.contains { $0.command == command })
            screen.chooseRow(command)
            draw(screen)
            XCTAssertEqual(field.edit.text, "wrold hello ")
            XCTAssertEqual(field.marks, [])
        }
    }

    func testARightWordHasThePlainMenu() throws {
        let (screen, field) = try open()
        type("hello wrold ", screen, field)
        let menu = try menu(screen, field, at: 2)
        XCTAssertEqual(menu.rows.map(\.command), LoomEditCommand.editing)
        XCTAssertEqual(menu.frame.width, 160)
    }

    func testNoGuessesCannotBeChosen() throws {
        let (screen, field) = try open()
        type("qqqqqqqq hello ", screen, field)
        let menu = try menu(screen, field, at: 3), row = try XCTUnwrap(menu.rows.first)
        XCTAssertEqual(row.command, .noGuesses)
        XCTAssertNil(menu.command(at: CGPoint(x: row.frame.midX, y: row.frame.midY)))
        screen.chooseRow(.noGuesses)
        XCTAssertEqual(field.edit.text, "qqqqqqqq hello ")
    }

    func testTheMenuKeepsItsLastRowInsideASmallWindow() throws {
        let words = (0..<20).map { "wa\(String(UnicodeScalar(UInt8(97 + $0))))d" }.joined(separator: "\n")
        Screen.speller = try dictionaryChecker(affixes: "SET UTF-8\nTRY abcdefghijklmnopqrst\n", words: "20\n\(words)\n")
        let small = CGSize(width: 300, height: 360)
        let screen = try Screen(document: LoomCompiler.compile("TextField(\"Message\").id(\"name\").lineLimit(5).frame(width: 300, height: 90)"), title: "", size: small, state: [:])
        screen.frame(small, scale: 1, time: 0)
        XCTAssertTrue(screen.focus(on: "name"))
        let field = try XCTUnwrap(screen.typing)
        for letter in "wazd " { screen.edit(0, session: field.session, range: nil, text: String(letter), selected: nil) }
        screen.frame(small, scale: 1, time: 0)
        screen.down(CGPoint(x: 20, y: 14), button: 1, clicks: 1, modifiers: 0)
        let menu = try XCTUnwrap(screen.openMenu), last = try XCTUnwrap(menu.rows.last)
        XCTAssertEqual(last.command, .selectAll)
        XCTAssertLessThanOrEqual(last.frame.maxY, small.height)
        XCTAssertGreaterThan(menu.rows.count, LoomEditCommand.editing.count + 2)
    }
}
