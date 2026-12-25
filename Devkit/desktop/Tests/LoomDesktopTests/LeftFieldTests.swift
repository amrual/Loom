#if LOOM_PORTABLE
@testable import LoomDesktop
import CLoomHost
import LoomCompiler
import LoomCore
import LoomNavigation
@_spi(LoomTools) import LoomUI
import XCTest

final class LeftFieldTests: XCTestCase {
    private let size = CGSize(width: 200, height: 200)
    private var window: LoomViewWindow!
    private var stage: DesktopStage!
    private var session: UInt32 = 0

    override func setUpWithError() throws {
        try super.setUpWithError()
        prepareDesktopText()
        DesktopStage.install()
        Screen.isWindowActive = { true }
        window = LoomViewWindow(size: size)
        stage = try DesktopStage(window, title: "Chats")
        stage.show()
    }

    override func tearDown() {
        (Desktop.layers, Desktop.screen, Desktop.back, Desktop.stage) = ([], nil, nil, nil)
        LoomView.makeSurface = nil
        LoomHostMotion.now = { LoomHostClock.now }
        LoomHostMotion.onNeedsFrame = nil
        Screen.isWindowActive = loom_host_active
        (window, stage, session) = (nil, nil, 0)
        super.tearDown()
    }

    private func page(_ source: String) throws -> LoomView {
        let view = LoomView(document: try LoomCompiler.compile(source), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 0, width: 200, height: 100), trust: .app)
        window.root.addSubview(view)
        view.updateNow()
        (view.surface as? Screen)?.onFieldSync = { [unowned self] field, _ in session = field?.session ?? 0 }
        draw()
        return view
    }

    private func draw() {
        for _ in 0..<2 {
            _ = RunLoop.main.run(mode: .default, before: .distantPast)
            Desktop.ahead += 0.5
            frame(Float(size.width), Float(size.height), 1, LoomHostClock.now)
        }
    }

    private func type(_ text: String) {
        for character in text.map(String.init) {
            if stage.takesText(0, session: session, range: nil, text: character, selected: nil) { continue }
            Desktop.screen?.edit(0, session: session, range: nil, text: character, selected: nil)
        }
    }

    func testAFieldThatTheWindowLeftTakesNoMoreLetters() throws {
        let view = try page("state query = \"\"\nSearchField(text: $query).fillWidth().frame(height: 40).id(\"search\")")
        XCTAssertTrue(view.focusField(id: "search"))
        draw()
        type("a")
        XCTAssertEqual(view.runtime.value(of: "query")?.asString, "a")
        window.makeFirstResponder(nil)
        draw()
        XCTAssertEqual((view.surface as? Screen)?.editing, false)
        type("b")
        XCTAssertEqual(view.runtime.value(of: "query")?.asString, "a")
    }

    func testTheFieldTakesLettersAgainWhenTheWindowComesBack() throws {
        let view = try page("state query = \"\"\nSearchField(text: $query).fillWidth().frame(height: 40).id(\"search\")")
        XCTAssertTrue(view.focusField(id: "search"))
        let field = window.focusTarget
        window.makeFirstResponder(nil)
        draw()
        window.makeFirstResponder(field)
        draw()
        type("b")
        XCTAssertEqual((view.surface as? Screen)?.editing, true)
        XCTAssertEqual(view.runtime.value(of: "query")?.asString, "b")
    }

    func testMovingToAnotherFieldOfTheSamePageKeepsTheSecondOne() throws {
        let view = try page("state a = \"\"\nstate b = \"\"\nVStack { SearchField(text: $a).frame(height: 40).id(\"a\")\nSearchField(text: $b).frame(height: 40).id(\"b\") }.fillWidth()")
        XCTAssertTrue(view.focusField(id: "a"))
        draw()
        XCTAssertTrue(view.focusField(id: "b"))
        draw()
        type("x")
        XCTAssertEqual(view.runtime.value(of: "a")?.asString, "")
        XCTAssertEqual(view.runtime.value(of: "b")?.asString, "x")
    }
}
#endif
