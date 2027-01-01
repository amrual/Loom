@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import XCTest

final class CopyMenuTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 400, height: 100) }
    private var copies: [String] = []
    private var copy: (String) -> Bool = { _ in false }

    override func setUp() {
        prepareDesktopText()
        copy = Screen.copy
        Screen.copy = { text in
            self.copies.append(text)
            return true
        }
    }

    override func tearDown() { Screen.copy = copy }

    private func point(_ screen: Screen, _ word: String) throws -> CGPoint {
        var label: Element?
        screen.change(0) { runtime in
            if runtime.root.kind == .text { label = runtime.root }
            runtime.root.forEachDescendant { if label == nil, $0.kind == .text { label = $0 } }
        }
        let placed = screen.type.placed(try XCTUnwrap(label)), text = placed.text, found = try XCTUnwrap(text.range(of: word))
        let start = text.utf8.distance(from: text.startIndex, to: found.lowerBound)
        let rect = try XCTUnwrap(placed.rects(start..<start + word.utf8.count).first)
        return CGPoint(x: rect.midX, y: rect.midY)
    }

    private func choose(_ screen: Screen) throws {
        let row = try XCTUnwrap(screen.openMenu?.rows.first).frame, p = CGPoint(x: row.midX, y: row.midY)
        XCTAssertEqual(screen.openMenu?.rows.count, 1)
        screen.click(p)
        XCTAssertNil(screen.openMenu)
    }

    func testTheSelectionIsCopiedFromAnywhereInItsText() throws {
        let screen = try open("Text(\"Hello brave world\").selectable().frame(width: 400, height: 100)")
        screen.click(try point(screen, "world"), button: 1)
        XCTAssertNil(screen.openMenu)
        screen.click(try point(screen, "brave"), clicks: 2)
        for word in ["brave", "world"] {
            screen.click(try point(screen, word), button: 1)
            XCTAssertEqual(screen.openMenu?.rows.map(\.command), [.copy])
            try choose(screen)
            XCTAssertEqual(screen.selectedText, "brave")
        }
        screen.click(CGPoint(x: 200, y: 5), button: 1)
        XCTAssertNil(screen.openMenu)
        XCTAssertEqual(copies, ["brave", "brave"])
    }

    func testNoMenuOpensBesideAClosedSpoiler() throws {
        let screen = try open("Text(spans: [[\"text\": \"one\\n\"], [\"text\": \"hidden\", \"spoiler\": true]]).onLink { }.font(size: 13).lineHeight(points: 40)")
        let text = try XCTUnwrap(screen.runtime.root), x = 10.0
        func pointed(_ y: CGFloat) -> PointedText? { screen.hostedPage?.text(text, at: CGPoint(x: x, y: y)) }
        let above = try XCTUnwrap(stride(from: 1.0, to: 39.0, by: 0.25).first { pointed($0)?.touchesSpoiler == true })
        XCTAssertEqual(pointed(above)?.isConcealed, false)
        XCTAssertFalse(screen.menu(CGPoint(x: x, y: above)))
        XCTAssertNil(screen.openMenu)
        XCTAssertTrue(screen.menu(CGPoint(x: x, y: above - 0.25)))
        XCTAssertNotNil(screen.openMenu)
    }

    func testADoubleClickSelectsTheWholeLink() throws {
        let screen = try open("Text(\"See [our **full** terms](https://example.com/terms) or [telegram.org/blog](https://telegram.org/blog) now\").markdown().selectable().frame(width: 400, height: 100)")
        for (word, selected) in [("full", "our full terms"), ("telegram", "telegram.org/blog"), ("blog", "telegram.org/blog"), ("See", "See"), ("now", "now")] {
            screen.click(try point(screen, word), clicks: 2)
            XCTAssertEqual(screen.selectedText, selected)
        }
        let link = try point(screen, "blog"), after = try point(screen, "now")
        screen.down(link, button: 0, clicks: 2, modifiers: 0)
        screen.move(after, held: true)
        XCTAssertEqual(screen.selectedText, "telegram.org/blog now")
        XCTAssertEqual(events, [])
    }

    func testAHiddenContainerDropsTheSelection() throws {
        let screen = try open("""
        state gone = false
        on hide() { gone = true }
        VStack { Text("Hello brave world").selectable().frame(width: 400, height: 100) }.hidden(gone)
        """)
        screen.click(try point(screen, "brave"), clicks: 2)
        XCTAssertEqual(screen.selectedText, "brave")
        screen.send("hide")
        screen.frame(size, scale: 1, time: 1)
        XCTAssertNil(screen.selectedText)
    }

    func testALinkCopiesItsAddress() throws {
        let screen = try open("Text(\"See [our **full** terms](https://example.com/terms) now\").markdown().selectable().frame(width: 400, height: 100).onLink { emit(\"link\", url) }")
        screen.click(try point(screen, "full"), button: 1)
        XCTAssertEqual(screen.openMenu?.rows.map(\.command), [.copyLink])
        XCTAssertEqual(screen.selectedText, "our full terms")
        try choose(screen)
        XCTAssertEqual(copies, ["https://example.com/terms"])
        XCTAssertEqual(events, [])
    }

    func testAClickThatClosesTheMenuOpensNoLink() throws {
        let screen = try open("Text(\"Our [terms](https://example.com/terms) are long\").markdown().selectable().frame(width: 400, height: 100).onLink { emit(\"link\", url) }")
        let link = try point(screen, "terms")
        screen.click(CGPoint(x: link.x + 3, y: link.y), button: 1)
        XCTAssertNotNil(screen.openMenu)
        for expected in [[], ["link https://example.com/terms"]] {
            screen.click(link)
            XCTAssertNil(screen.openMenu)
            XCTAssertEqual(events, expected)
        }
    }

    func testATextWithLinkHandlingCopiesTheWordOrAllOfIt() throws {
        let screen = try open("Text(\"Plain footer text\").frame(width: 400, height: 100).onLink { }")
        screen.click(try point(screen, "footer"), button: 1)
        try choose(screen)
        XCTAssertNil(screen.selectedText)
        screen.click(CGPoint(x: 390, y: try point(screen, "footer").y), button: 1)
        try choose(screen)
        XCTAssertEqual(copies, ["footer", "Plain footer text"])
    }

    func testARowKeepsItsOwnMenuUntilItsTextHasSomethingToCopy() throws {
        let screen = try open("""
        ZStack { Text("Hello world").selectable().frame(width: 400, height: 100) }.frame(width: 400, height: 100).onMenu { emit("row", x, y) }
        """)
        let word = try point(screen, "world")
        screen.click(word, button: 1)
        XCTAssertNil(screen.openMenu)
        XCTAssertEqual(events.map { $0.prefix(3) }, ["row"])
        screen.click(word, clicks: 2)
        screen.click(word, button: 1)
        XCTAssertEqual(events.count, 1)
        try choose(screen)
        XCTAssertEqual(copies, ["world"])
    }

    func testTheTextsOwnMenuAndPlainTextStayAsTheyAre() throws {
        let own = try open("Text(\"Hello world\").selectable().frame(width: 400, height: 100).onMenu { emit(\"own\") }")
        own.click(try point(own, "world"), clicks: 2)
        own.click(try point(own, "world"), button: 1)
        XCTAssertNil(own.openMenu)
        XCTAssertEqual(events, ["own"])
        let plain = try open("Text(\"Hello world\").frame(width: 400, height: 100)")
        plain.click(try point(plain, "world"), button: 1)
        XCTAssertNil(plain.openMenu)
    }

    func testAnOpenMenuTakesTheKeysBeforeTheDocument() throws {
        let screen = try open("""
        on key(name) { emit("key", name) }
        Text("Hello world").selectable().frame(width: 400, height: 100)
        """)
        screen.click(try point(screen, "world"), clicks: 2)
        screen.click(try point(screen, "world"), button: 1)
        XCTAssertTrue(screen.takes("escape", modifiers: 0))
        XCTAssertNil(screen.openMenu)
        XCTAssertEqual(events, [])
    }

    func testTheKeyboardCopiesAndEscapeCloses() throws {
        let screen = try open("Text(\"Hello world\").selectable().frame(width: 400, height: 100)")
        screen.click(try point(screen, "world"), clicks: 2)
        screen.click(try point(screen, "world"), button: 1)
        screen.key("escape", modifiers: 0)
        XCTAssertNil(screen.openMenu)
        XCTAssertEqual(copies, [])
        screen.click(try point(screen, "world"), button: 1)
        screen.key("down", modifiers: 0)
        screen.key("enter", modifiers: 0)
        XCTAssertEqual(copies, ["world"])
    }
}
