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
        spoilers.reveal(text)
        spoilers.reveal(other)
        XCTAssertFalse(spoilers.cover(outside: root))
        screen.runtime.set("word", .string("news"))
        screen.updateNow()
        XCTAssertFalse(spoilers.reveals(text))
        XCTAssertTrue(spoilers.reveals(other))
        spoilers.time = Spoilers.duration
        screen.runtime.set("word", .string("gone"))
        screen.updateNow()
        XCTAssertFalse(spoilers.reveals(other))
        XCTAssertEqual(spoilers.shown(other, other.textRuns, drawing: true), 1)
        XCTAssertFalse(spoilers.cover(outside: root))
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
        let (view, screen, _) = try show("VStack(alignment: .leading) { Text(\"office fix\") }")
        var time = 0.0
        func frame() {
            time += 1
            screen.frame(view.bounds.size, scale: 1, time: time)
        }
        frame()
        var results: [[String: Value]] = []
        let finder = LoomPageFinder(projection: LoomTextFindProjection())
        finder.onResult = { results.append($0) }
        func search(_ query: String) -> [String: Value]? {
            results = []
            finder.find(query, in: view)
            for _ in 0 ..< 200 where results.last?["status"] != .string("complete") {
                let turn = expectation(description: "turn")
                DispatchQueue.main.async { turn.fulfill() }
                wait(for: [turn], timeout: 1)
                frame()
            }
            return results.last
        }
        XCTAssertEqual(search("i"), ["status": "complete", "count": 2, "kept": .null])
        XCTAssertEqual(search("ice"), ["status": "complete", "count": 1, "kept": .null])
        finder.close()
    }
}
