@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class EditMenuWordsTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 900, height: 300) }
    private let russian = ["VoiceOver.Common.Undo": "Отменить", "VoiceOver.Common.Redo": "Повторить", "uRl-iY-unG.title": "Вырезать", "x3v-GG-iWU.title": "Копировать", "gVA-U4-sdL.title": "Вставить",
                           "pa3-QI-u2k.title": "Удалить", "Ruw-6m-B2m.title": "Выбрать все", "Text.Context.Copy.Link": "Копировать ссылку"]

    private func open(_ source: String, _ strings: [String: String]) throws -> Screen {
        let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:], fallback: DefaultEnvironment(strings: strings))
        screen.frame(size, scale: 1, time: 0)
        return screen
    }

    private func field(_ strings: [String: String], _ modifiers: String = "") throws -> (screen: Screen, menu: PageMenu) {
        let screen = try open("state text = \"word\"\nTextField(\"Name\", text: $text)\(modifiers).fillWidth().fillHeight()", strings)
        screen.click(CGPoint(x: 5, y: 150), button: 1)
        return (screen, try XCTUnwrap(screen.openMenu))
    }

    private func middle(of screen: Screen) throws -> CGPoint {
        let placed = screen.type.placed(screen.runtime.root), rect = try XCTUnwrap(placed.rects(0..<placed.text.utf8.count).first)
        return CGPoint(x: rect.midX, y: rect.midY)
    }

    private func width(_ word: String, on screen: Screen) -> CGFloat { screen.type.line(word, screen.type.palette.face(.init()), .clear).size.width }

    func testTheMenuOfAFieldIsInTheLanguageOfTheApp() throws {
        for modifiers in ["", ".secure()", ".lineLimit(5)"] {
            let (screen, menu) = try field(russian, modifiers), words = ["Отменить", "Повторить", "Вырезать", "Копировать", "Вставить", "Удалить", "Выбрать все"]
            XCTAssertEqual(screen.accessNodes().map(\.label), words, modifiers)
            XCTAssertEqual(menu.rows.map(\.title), words, modifiers)
        }
    }

    func testACommandWithoutATextOfTheAppStaysEnglish() throws {
        XCTAssertEqual(try field(["uRl-iY-unG.title": "Ausschneiden"]).screen.accessNodes().map(\.label), ["Undo", "Redo", "Ausschneiden", "Copy", "Paste", "Delete", "Select All"])
    }

    func testTheCopyMenusAreInTheLanguageOfTheApp() throws {
        let screen = try open("Text(\"[terms](https://example.com/terms)\").markdown().selectable().frame(width: 900, height: 300).onLink { emit(\"link\", url) }", russian)
        screen.click(try middle(of: screen), button: 1)
        XCTAssertEqual(screen.openMenu?.rows.map(\.title), ["Копировать ссылку"])
        XCTAssertEqual(screen.openMenu?.copied, "https://example.com/terms")
        XCTAssertEqual(screen.accessNodes().map(\.label), ["Копировать ссылку"])
        let text = try open("Text(\"word\").selectable().frame(width: 900, height: 300)", russian), word = try middle(of: text)
        for clicks in 1...2 { text.down(word, button: 0, clicks: clicks, modifiers: 0) }
        text.up(word, button: 0, clicks: 2, modifiers: 0)
        text.click(word, button: 1)
        XCTAssertEqual(text.openMenu?.copied, "word")
        XCTAssertEqual(text.accessNodes().map(\.label), ["Копировать"])
    }

    func testTheMenuIsAsWideAsItsLongestWord() throws {
        for (word, expected) in [("All", 160), ("Выделить весь текст этого поля", nil), (String(repeating: "Выделить ", count: 20), 320)] as [(String, CGFloat?)] {
            let (screen, menu) = try field(["Ruw-6m-B2m.title": word]), width = width(word, on: screen)
            XCTAssertEqual(menu.frame.width, expected ?? width.rounded(.up) + 30, word)
            if expected == nil { XCTAssertTrue((131...290).contains(width) && menu.rows.allSatisfy { $0.frame.width - 20 >= width }) }
        }
    }

    func testAScreenReaderNamesTheFieldsOfATimeAndOfACodeInTheLanguageOfTheApp() throws {
        let source = "VStack { TimePicker(time: [\"hours\": 9, \"minutes\": 5, \"seconds\": 7]).frame(width: 120, height: 30); CodeField(count: 2) }"
        let words = ["VoiceOver.Common.Time": "Время", "VoiceOver.Common.Hours": "Часы", "VoiceOver.Common.Minutes": "Минуты", "VoiceOver.Common.DigitOf": "Цифра %1$d из %2$d"]
        XCTAssertEqual(try open(source, words).accessNodes().map(\.label), ["Время", "Часы", "Минуты", "Seconds", "", "Цифра 1 из 2", "Цифра 2 из 2"])
        XCTAssertEqual(try open(source, [:]).accessNodes().map(\.label), ["Time", "Hours", "Minutes", "Seconds", "", "Digit 1 of 2", "Digit 2 of 2"])
    }
}
