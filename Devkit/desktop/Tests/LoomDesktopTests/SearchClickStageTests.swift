@testable import LoomDesktop
@_spi(LoomDesktop) @testable import LoomRenderer
import LoomCompiler
import LoomCore
@testable import LoomUI
import XCTest

class FieldClickStageTestCase: WindowStageTestCase {
    override var size: CGSize { CGSize(width: 200, height: 160) }

    func write(_ text: String, in page: Screen, at point: CGPoint? = nil, host: TestRenderWindow? = nil, frames: Int = 1) throws {
        if let point { for kind: UInt32 in 1...2 { mouse(kind, Float(point.x), Float(point.y), 0, 1, 0) } }
        stageFrames(size, 2, step: 0.5)
        typeText(0, session: try XCTUnwrap(host == nil ? page.editorSession : host?.field?.session), text: text)
        stageFrames(size, frames, step: frames == 1 ? 0.1 : 0.5)
    }

    func showFields(_ source: String, focus: String? = nil, draw: Bool = true) throws -> (LoomView, Screen) {
        hold(Screen.isWindowActive, { true }) { Screen.isWindowActive = $0 }
        let view = LoomView(document: try LoomCompiler.compile(source), frame: window.root.bounds, trust: .app)
        window.root.addSubview(view)
        view.updateNow()
        if draw { stageFrames(size, 2, step: 0.5) }
        if let focus { XCTAssertTrue(view.focusField(id: focus)) }
        return (view, try XCTUnwrap(view.surface as? Screen))
    }
}

final class SearchClickStageTests: FieldClickStageTestCase {
    func testAClickedSearchHasOneOwnerAndTakesLetters() throws {
        let (view, page) = try showFields(#"""
        state query = ""
        state log = ""
        VStack(spacing: 0) {
            SearchField("Search", text: $query).frame(width: 200, height: 40).id("search").onFocus { log = "\(log)\(focused) \(responder), " }
            Spacer()
        }
        """#)
        for (text, query) in [("cat", "cat"), ("s", "cats")] {
            try write(text, in: page, at: CGPoint(x: 150, y: 20))
            XCTAssertEqual(view.runtime.value(of: "query"), .string(query))
        }
        XCTAssertEqual(view.runtime.value(of: "log"), .string("true true, "))
        for (query, log) in [("", "true true, "), ("", "true true, false false, ")] {
            for kind: UInt32 in 1...2 { mouse(kind, 183, 20, 0, 1, 0) }
            stageFrames(size, 2, step: 0.5)
            XCTAssertEqual(view.runtime.value(of: "query"), .string(query))
            XCTAssertEqual(view.runtime.value(of: "log"), .string(log))
        }
    }

    func testAPressOnAViewThatStopsWhileHeldDoesNothing() throws {
        let (view, _) = try showFields(#"""
        state query = "cat"
        state sent = 0
        state held = 0
        state locked = false
        state waiting = false
        VStack(spacing: 0) {
            SearchField("Search", text: $query).frame(width: 200, height: 40).disabled(locked).busy(waiting)
            Button("Send") { sent = sent + 1 }.onLongPress { held = held + 1 }.frame(width: 200, height: 40).disabled(locked).busy(waiting)
            Spacer()
        }
        """#)
        for stops in ["locked", "waiting", nil] {
            for (y, frames) in [(20.0, 1), (60, 1), (60, 3)] {
                for name in ["locked", "waiting"] { view.runtime.set(name, .bool(false)) }
                view.runtime.set("query", .string("cat"))
                view.runtime.set("sent", .int(0))
                view.runtime.set("held", .int(0))
                stageFrames(size, 2, step: 0.5)
                let point = CGPoint(x: y == 20 ? 183 : 100, y: y)
                mouse(1, Float(point.x), Float(point.y), 0, 1, 0)
                if let stops { view.runtime.set(stops, .bool(true)) }
                stageFrames(size, frames, step: frames == 1 ? 0.05 : 0.5)
                mouse(2, Float(point.x), Float(point.y), 0, 1, 0)
                stageFrames(size, 2, step: 0.5)
                let told = ["query", "sent", "held"].map { view.runtime.value(of: $0) }
                let sent = y == 60 && frames == 1 ? 1 : 0, held = y == 60 && frames == 3 ? 1 : 0
                let expected: [Value?] = stops == nil ? [.string(y == 20 ? "" : "cat"), .int(sent), .int(held)] : [.string("cat"), .int(0), .int(0)]
                XCTAssertEqual(told, expected, "\(stops ?? "ready") at \(y), \(frames) frames")
            }
        }
    }

    func testAReleasedPressLooksRestedWithoutAnotherEvent() throws {
        let (view, page) = try showFields(#"""
        Rect().fill("#c02020").frame(width: 100, height: 40).pressScale(0.5).onTap {}.id("key")
        """#)
        let point = CGPoint(x: 50, y: 20)
        func drawn() -> [UInt8]? { page.picture(of: view.runtime.root, scale: 1)?.pixels }
        let rest = drawn(), host = TestRenderWindow(), shown = RenderWindows.current
        XCTAssertEqual(rest?.contains { $0 != 0 }, true)
        RenderWindows.current = host
        defer { RenderWindows.current = shown }
        mouse(1, Float(point.x), Float(point.y), 0, 1, 0)
        stageFrames(size, 4, step: 0.5)
        XCTAssertNotEqual(drawn(), rest)
        host.redraws = 0
        mouse(2, Float(point.x), Float(point.y), 0, 1, 0)
        XCTAssertGreaterThan(host.redraws, 0, "the release asks for a frame by itself")
        stageFrames(size, 4, step: 0.5)
        XCTAssertEqual(drawn(), rest)
    }

    func testTheClearButtonOfASearchInsideAHeaderEmptiesIt() throws {
        let (view, page) = try showFields(#"""
        state query = ""
        state searching = false
        component Header() {
            ZStack(alignment: .topLeading) {
                Text("Settings").margin(leading: 60, top: 10)
                HStack(spacing: 0) {
                    Rect().frame(width: 20, height: 20).margin(leading: 10)
                    ZStack { ZStack { content }.frame(height: 30).fillWidth() }.frame(height: 30).fillWidth().margin(h: 10)
                }.frame(height: 50).fillWidth().margin(top: 40)
            }.frame(height: 90).fillWidth()
        }
        VStack(spacing: 0) {
            Header() { SearchField("Search", text: $query).frame(height: 30).fillWidth().id("search").onFocus { searching = focused } }
            Spacer()
        }
        """#)
        for text in ["cat", "dog"] {
            try write(text, in: page, at: CGPoint(x: 100, y: 65), frames: 2)
            XCTAssertEqual(view.runtime.value(of: "query"), .string(text))
            for kind: UInt32 in 1...2 { mouse(kind, 176, 65, 0, 1, 0) }
            stageFrames(size, 2, step: 0.5)
            XCTAssertEqual(view.runtime.value(of: "query"), .string(""))
            XCTAssertEqual(view.runtime.value(of: "searching"), .bool(true))
        }
    }
}
