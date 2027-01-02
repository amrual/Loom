import LoomApp; @testable import LoomDesktop
@testable import LoomRenderer
import Foundation
import LoomCompiler
import LoomCore
import XCTest
import LoomNavigation
@testable import LoomUI

final class FoundTextTests: DesktopTextTestCase {
    private func screen(_ source: String, size: CGSize = CGSize(width: 400, height: 100)) throws -> Screen {
        try open(source, size: size)
    }

    func testASpoilerIsCoveredWhenItLeavesOrChanges() throws {
        let screen = try screen("""
        state word = "secret"
        VStack { Text(spans: [["text": word, "spoiler": true]]).id("text")  if word != "gone" { Text(spans: [["text": "other", "spoiler": true]]).id("other") } }
        """)
        let spoilers = screen.type.spoilers, root = try XCTUnwrap(screen.runtime.root), text = try XCTUnwrap(screen.element(withId: "text")), other = try XCTUnwrap(screen.element(withId: "other"))
        var changes = 0
        screen.spoilersChanged = { changes += 1 }
        spoilers.reveal(text)
        spoilers.reveal(other)
        XCTAssertFalse(spoilers.cover(outside: root))
        screen.runtime.set("word", .string("news"))
        screen.updateNow()
        XCTAssertEqual(changes, 1)
        XCTAssertFalse(spoilers.reveals(text))
        XCTAssertTrue(spoilers.reveals(other))
        spoilers.time = Spoilers.duration
        screen.runtime.set("word", .string("gone"))
        screen.updateNow()
        XCTAssertEqual(changes, 2)
        XCTAssertFalse(spoilers.reveals(other))
        XCTAssertEqual(spoilers.shown(other, other.textRuns, drawing: true), 1)
        XCTAssertFalse(spoilers.cover(outside: root))
    }

    private func shot(_ source: String, then change: (Screen) -> Void = { _ in }, marks: ((Screen) throws -> [FoundMark])? = nil) throws -> Data {
        let folder = try temporaryFolder()
        let page = folder.appendingPathComponent("page.loom"), image = folder.appendingPathComponent("page.png")
        try Data(source.utf8).write(to: page)
        let options = try Options([page.path, "--size", "200x60", "--scale", "1", "--shot", image.path]), screen = try Screen(options)
        if let marks {
            screen.frame(CGSize(width: 200, height: 60), scale: 1, time: 0)
            screen.painter.mark(try marks(screen))
        }
        change(screen)
        XCTAssertTrue(try runLed(screen, options))
        return try Data(contentsOf: image)
    }

    func testAMarkIsPaintedOverItsTextOnly() throws {
        let rect = CGRect(x: 8, y: 6, width: 40, height: 14), ink = Ink(1, 0, 0, 0.4)
        func page(_ over: String) -> String {
            "ZStack(alignment: .topLeading) { Text(\"one two three\").frame(width: 160, height: 40).margin(leading: 20, top: 10).id(\"text\")  \(over) }.frame(width: 200, height: 60)"
        }
        let plain = try shot(page("")), marked = try shot(page("")) { screen in
            [FoundMark(element: try XCTUnwrap(screen.element(withId: "text")), rects: [rect], ink: ink)]
        }
        XCTAssertNotEqual(marked, plain)
        XCTAssertEqual(marked, try shot(page("Rect().fill(\"#ff000066\").frame(width: 40, height: 14).margin(leading: 28, top: 16)")))
        XCTAssertEqual(try shot(page("")) { _ in [FoundMark(element: nil, rects: [rect], ink: ink)] }, plain)
    }

    func testAnOldMarkIsNotPaintedOverANewText() throws {
        func page(_ word: String) -> String { "state word = \"\(word)\"\nVStack { Text(word).frame(width: 160, height: 40).id(\"text\") }.frame(width: 200, height: 60)" }
        let marked = try shot(page("one"), then: { $0.runtime.set("word", .string("two")) }) { screen in
            [FoundMark(element: try XCTUnwrap(screen.element(withId: "text")), rects: [CGRect(x: 8, y: 6, width: 40, height: 14)], ink: Ink(1, 0, 0, 0.4))]
        }
        XCTAssertEqual(marked, try shot(page("two")))
    }

    func testNewMarksReplaceTheOldOnesInARecordedRow() throws {
        let screen = try screen("ScrollView { List(spacing: 0) { for i in range(0, 4) key i { HStack { Text(\"row \\(i)\").id(\"row_\\(i)\") }.frame(height: 20) } } }")
        let row = try XCTUnwrap(screen.element(withId: "row_1")), ink = Ink(1, 0, 0, 0.4)
        for time in 1...3 { screen.frame(CGSize(width: 400, height: 100), scale: 1, time: Double(time)) }
        func picture(_ time: Double) throws -> Data {
            try paintedData(screen.size) { scale in screen.frame(screen.size, scale: scale, time: time) }
        }
        let plain = try picture(4)
        screen.painter.mark([FoundMark(element: row, rects: [CGRect(x: 0, y: 0, width: 10, height: 10)], ink: ink)])
        XCTAssertNotEqual(try picture(5), plain)
        XCTAssertEqual(screen.painter.found.count, 1)
        screen.painter.mark([])
        XCTAssertTrue(screen.painter.found.isEmpty)
        XCTAssertEqual(try picture(6), plain)
    }

    private func show(_ source: String) throws -> (view: LoomView, screen: Screen, frame: () -> Void) {
        DesktopStage.install()
        let size = CGSize(width: 300, height: 120), window = LoomViewWindow(size: size), stage = try DesktopStage(window, title: "Find"), drew = Desktop.drawsFrames
        Desktop.drawsFrames = true
        addTeardownBlock { withExtendedLifetime(stage) { (LoomView.makeSurface, Desktop.drawsFrames) = (nil, drew) } }
        let view = LoomView(document: try LoomCompiler.compile(source, trust: .app), frame: CGRect(origin: .zero, size: size), trust: .app)
        window.root.addSubview(view)
        let frame = { stage.arrange(in: size, scale: 1, time: 0) }
        frame()
        return (view, try XCTUnwrap(view.surface as? Screen), frame)
    }

    func testThePageItselfFindsAndRevealsItsRows() throws {
        let (view, screen, _) = try show("""
        ScrollView { List(spacing: 0) { for i in range(0, 60) key i {
            VStack(alignment: .leading) { Text("row \\(i) needle").padding(h: 10).id("row_\\(i)") }.frame(height: 30)
        } } }
        """)
        var time = 0.0
        func frame() {
            time += 1
            screen.frame(view.bounds.size, scale: 1, time: time)
        }
        frame()
        var results: [[String: Value]] = []
        let finder = LoomPageFinder(projection: LoomTextFindProjection())
        finder.onResult = { results.append($0) }
        func settle(_ count: Int) {
            for _ in 0 ..< 200 where results.count < count {
                let turn = expectation(description: "turn")
                DispatchQueue.main.async { turn.fulfill() }
                wait(for: [turn], timeout: 1)
                frame()
            }
        }
        finder.find("NEEDLE", in: view)
        settle(2)
        XCTAssertEqual(results.last, ["status": "complete", "count": 60, "kept": .null])
        finder.select(45)
        frame()
        XCTAssertEqual(try XCTUnwrap(view.firstScroll()).scrollOffset.y, 45 * 30 + 15 - 60, accuracy: 12)
        XCTAssertEqual(results.count, 2)
        finder.close()
    }

    func testAPartOfALigatureIsFound() throws {
        let (view, _, _) = try show("VStack(alignment: .leading) { Text(\"office fix\") }")
        let snapshot = view.renderedTextSnapshot()
        XCTAssertEqual(snapshot.matches("i").count, 2)
        XCTAssertEqual(snapshot.matches("ice").count, 1)
    }

    func testAWheelInsideTheBuiltRowsRaisesTheNotice() throws {
        let (view, screen, frame) = try show("ScrollView { VStack(alignment: .leading) { Rect().frame(width: 20, height: 60)  Text(\"needle\").id(\"text\")  Rect().frame(width: 20, height: 400) } }")
        screen.frame(view.frame.size, scale: 1, time: 0)
        frame()
        let snapshot = view.renderedTextSnapshot(), text = try XCTUnwrap(view.element(id: "text")), place = view.surface.shownFrame(of: text).frame.minY
        XCTAssertEqual(snapshot.matches("needle").count, 1)
        frame()
        XCTAssertTrue(view.isCurrent(snapshot))
        scroll(20, 60, 0, -30, false)
        frame()
        XCTAssertFalse(view.isCurrent(snapshot))
        XCTAssertEqual(view.renderedTextSnapshot().matches("needle").count, 1)
        XCTAssertLessThan(view.surface.shownFrame(of: text).frame.minY, place)
    }
}
