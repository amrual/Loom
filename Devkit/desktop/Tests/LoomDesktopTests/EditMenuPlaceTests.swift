#if os(Linux) || os(Windows)
import CLoomHost
@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class EditMenuPlaceTests: OpenStageTestCase {
    private let size = CGSize(width: 420, height: 260)

    private func mouse(_ kind: UInt32, _ p: CGPoint, secondary: Bool = false) { loom_host_send_mouse(kind, Float(p.x), Float(p.y), secondary, 1) }

    private func right(_ x: Double, _ y: Double) { for kind: UInt32 in 1...2 { mouse(kind, CGPoint(x: x, y: y), secondary: true) } }

    private func release(at p: CGPoint) { for kind: UInt32 in 1...2 { mouse(kind, p) } }

    private func stroke(_ name: String) { XCTAssertTrue(loom_host_send_key(name, false, false), name) }

    private func middle(_ command: LoomEditCommand, of screen: Screen) -> CGPoint {
        guard let row = screen.openMenu?.rows.first(where: { $0.command == command })?.frame else {
            XCTFail("no \(command) in the menu")
            return .zero
        }
        return CGPoint(x: row.midX, y: row.midY)
    }

    private func searchField(at origin: CGPoint) throws -> (stage: DesktopStage, field: LoomView, screen: Screen) {
        prepareDesktopText()
        let view = LoomView(document: try LoomCompiler.compile("""
        state query = "hello"
        SearchField("Search", text: $query, chrome: false).frame(width: 200, height: 30).id("query")
        """), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(origin: origin, size: CGSize(width: 200, height: 30)), trust: .app)
        window = LoomViewWindow(size: size)
        window.root.addSubview(view)
        stage = try DesktopStage(window, title: "Search")
        stage.show()
        draw()
        XCTAssertTrue(view.focusField(id: "query"))
        draw()
        func editor(_ screen: Screen) -> Screen? { screen.typing != nil ? screen : screen.nestedScreens.lazy.compactMap(editor).first }
        return (stage, view, try XCTUnwrap(editor(stage.screen)))
    }

    private func draw() { frame(Float(size.width), Float(size.height), 1, LoomHostClock.now) }

    func testTheMenuOfASearchFieldIsWholeInTheWindow() throws {
        for origin in [CGPoint(x: 60, y: 60), CGPoint(x: 220, y: 230)] {
            let (stage, field, screen) = try searchField(at: origin)
            defer { withExtendedLifetime(field) {} }
            var all = CGPoint.zero
            ledSteps([
                { self.right(origin.x + 180, origin.y + 14) },
                {
                    guard let menu = screen.openMenu else { return XCTFail("no menu") }
                    XCTAssertEqual(menu.rows.map(\.command), LoomEditCommand.editing)
                    XCTAssertTrue(CGRect(origin: .zero, size: self.size).contains(menu.frame))
                    XCTAssertEqual(menu.rows.first?.frame.height, 26)
                    XCTAssertEqual(stage.screen.accessNodes().map(\.frame), menu.rows.map(\.frame))
                    all = self.middle(.selectAll, of: screen)
                    XCTAssertFalse(CGRect(origin: origin, size: CGSize(width: 200, height: 30)).contains(all))
                    self.mouse(0, all)
                },
                {
                    XCTAssertEqual(screen.openMenu?.selected, .selectAll)
                    self.release(at: all)
                },
                {
                    XCTAssertNil(screen.openMenu)
                    XCTAssertEqual(screen.typing?.edit.selected, "hello")
                },
            ])
        }
    }

    func testTheMenuOfASearchFieldIsInTheLanguageOfTheViewThatShowsIt() throws {
        let (stage, view, _) = try searchField(at: CGPoint(x: 60, y: 20))
        var steps: [() -> Void] = []
        for word in ["Ausschneiden", "Вырезать"] {
            steps += [
                {
                    view.update(context: LoomUIContext(theme: .light, localize: { $0 == "uRl-iY-unG.title" ? word : $0 }))
                    self.draw()
                    self.right(80, 35)
                },
                {
                    XCTAssertEqual(stage.screen.accessNodes().map(\.label), ["Undo", "Redo", word, "Copy", "Paste", "Delete", "Select All"])
                    self.stroke("escape")
                },
            ]
        }
        ledSteps(steps)
    }

    func testPastingWithTheKeyboardClosesTheMenuBeforeTheNextLetter() throws {
        let (stage, field, screen) = try searchField(at: CGPoint(x: 60, y: 60))
        defer { withExtendedLifetime(field) {} }
        let editor = try XCTUnwrap(screen.typing)
        editor.select(0..<5)
        ledSteps([
            { self.right(80, 75) },
            {
                XCTAssertTrue(stage.screen.showsMenu)
                stage.screen.paste("Anna")
            },
            {
                XCTAssertEqual(editor.edit.text, "Anna")
                XCTAssertFalse(stage.screen.showsMenu)
                loom_host_send_text(0, "s", .max, .max)
            },
            { XCTAssertEqual(editor.edit.text, "Annas") },
        ])
    }

    func testTheKeysOfTheMenuLeaveTheSearchFieldAlone() throws {
        let (stage, field, screen) = try searchField(at: CGPoint(x: 60, y: 60))
        defer { withExtendedLifetime(field) {} }
        screen.typing?.select(0..<5)
        ledSteps([
            { self.right(80, 75) },
            { self.stroke("down") },
            {
                XCTAssertEqual(screen.openMenu?.selected, .cut)
                self.stroke("shift-enter")
            },
            {
                XCTAssertEqual(screen.openMenu?.selected, .cut)
                self.stroke("escape")
            },
            {
                XCTAssertFalse(stage.screen.showsMenu)
                XCTAssertEqual(screen.typing?.edit.selected, "hello")
                self.right(80, 75)
            },
            { self.stroke("down") },
            { self.stroke("enter") },
            {
                XCTAssertFalse(stage.screen.showsMenu)
                XCTAssertEqual(screen.typing?.edit.text, "")
            },
        ])
    }

    private func menu(over under: LoomHostView) throws -> (stage: DesktopStage, field: LoomView, screen: Screen) {
        let shown = try searchField(at: CGPoint(x: 60, y: 20))
        under.frame = CGRect(x: 0, y: 60, width: 420, height: 200)
        shown.stage.window.root.addSubview(under)
        draw()
        return shown
    }

    private func opening(_ screen: Screen) -> [() -> Void] {
        [{ self.right(80, 35) }, { XCTAssertNotNil(screen.openMenu) }]
    }

    private func click(_ p: CGPoint) {
        mouse(0, p)
        mouse(1, p)
        mouse(3, CGPoint(x: p.x + 1, y: p.y))
        mouse(2, CGPoint(x: p.x + 1, y: p.y))
    }

    private func listener() throws -> (view: LoomView, heard: () -> [LoomEventKind]) {
        let view = LoomView(document: try LoomCompiler.compile("Rect().fillWidth().fillHeight()"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: .zero, trust: .app)
        var kinds: [LoomEventKind] = []
        view.onHostPrimaryPointer = { event, _ in
            kinds.append(event.eventKind)
            return true
        }
        view.onHostScrollWheel = { event in
            kinds.append(event.eventKind)
            return true
        }
        return (view, { kinds })
    }

    func testAViewThatTakesReleasesLeavesThemToTheMenuOverIt() throws {
        let magnified = LoomMagnifyView(LoomHostView(frame: CGRect(x: 0, y: 0, width: 420, height: 200)), contentSize: CGSize(width: 420, height: 200))
        let (view, heard) = try listener()
        for under in [magnified, view] as [LoomHostView] {
            let (_, field, screen) = try menu(over: under)
            defer { withExtendedLifetime(field) {} }
            ledSteps(opening(screen) + [
                { self.click(self.middle(.selectAll, of: screen)) },
                {
                    XCTAssertNil(screen.openMenu)
                    XCTAssertEqual(screen.typing?.edit.selected, "hello")
                },
            ])
        }
        XCTAssertEqual(heard(), [])
    }

    func testAPressThatClosesAMenuReachesNoViewAndTheNextOneDoes() throws {
        let (view, heard) = try listener(), (stage, field, screen) = try menu(over: view)
        defer { withExtendedLifetime(field) {} }
        ledSteps(opening(screen) + [
            { loom_host_send_scroll(400, 250, 0, -20) },
            {
                XCTAssertNotNil(screen.openMenu)
                self.click(CGPoint(x: 400, y: 250))
            },
            {
                XCTAssertFalse(stage.screen.showsMenu)
                XCTAssertEqual(heard(), [])
                self.click(CGPoint(x: 400, y: 250))
            },
            { XCTAssertEqual(heard(), [.primaryDown, .primaryDragged, .primaryUp]) },
        ])
    }

    func testAPressWhoseReleaseWasLostDoesNotHoldBackTheNextOne() throws {
        let (view, heard) = try listener(), (stage, field, screen) = try menu(over: view)
        defer { withExtendedLifetime(field) {} }
        ledSteps(opening(screen) + [
            { self.mouse(1, CGPoint(x: 400, y: 250)) },
            {
                XCTAssertFalse(stage.screen.showsMenu)
                self.release(at: CGPoint(x: 400, y: 250))
            },
            { XCTAssertEqual(heard(), [.primaryDown, .primaryUp]) },
        ])
    }

    func testAViewUnderTheMenuTakesNeitherItsPressesNorItsKeys() throws {
        let (stage, field, screen) = try searchField(at: CGPoint(x: 60, y: 20))
        defer { withExtendedLifetime(field) {} }
        let under = LoomView(document: try LoomCompiler.compile("Rect().fillWidth().fillHeight().onTap { emit(\"tapped\") }"), context: LoomUIContext(theme: .light, localize: { $0 }), frame: CGRect(x: 0, y: 60, width: 420, height: 200), trust: .app)
        var tapped = 0
        under.onEmit = { _, _ in tapped += 1 }
        stage.window.root.addSubview(under)
        draw()
        let editor = LoomTypesetEditor(attributes: [.font: LoomFont.systemFont(ofSize: 15)])
        editor.attach(to: under)
        draw()
        ledSteps([
            { self.right(80, 35) },
            {
                let all = self.middle(.selectAll, of: screen)
                XCTAssertTrue(under.frame.contains(all))
                self.release(at: all)
            },
            {
                XCTAssertEqual(screen.typing?.edit.selected, "hello")
                XCTAssertFalse(stage.isTyping)
                self.right(80, 35)
            },
            { self.release(at: CGPoint(x: 400, y: 250)) },
            {
                XCTAssertNil(screen.openMenu)
                XCTAssertNotNil(screen.typing)
                XCTAssertEqual(tapped, 0)
            },
        ])
    }

    func testARemovedViewTakesItsMenuWithIt() throws {
        for release in [false, true] {
            for name in ["enter", "escape", "down", "a"] {
                var (stage, field, screen): (DesktopStage, LoomView?, Screen?) = try searchField(at: CGPoint(x: 60, y: 60))
                weak var owner = screen
                var asked = 0
                ledSteps([
                    { self.right(80, 75) },
                    { self.stroke("down") },
                    {
                        XCTAssertTrue(stage.screen.showsMenu)
                        LoomHostMotion.onNeedsFrame = { asked += 1 }
                        stage.window.root.subviews.forEach { $0.removeFromSuperview() }
                        if release { (field, screen) = (nil, nil) }
                        self.stroke(name)
                    },
                    {
                        XCTAssertFalse(stage.screen.showsMenu)
                        XCTAssertNil(stage.screen.painter.menu)
                        XCTAssertTrue(stage.screen.accessNodes().allSatisfy { $0.role != .menuItem })
                        self.stroke(name)
                    },
                    { XCTAssertFalse(stage.screen.showsMenu) },
                ])
                withExtendedLifetime(field) {}
            }
        }
    }

    func testEscapeClosesTheMenuBeforeTheWindowHearsIt() throws {
        let (stage, field, screen) = try searchField(at: CGPoint(x: 60, y: 60))
        defer { withExtendedLifetime(field) {} }
        var heard = 0
        stage.window.router.setKey(try XCTUnwrap(LoomKeyNames.code(of: "escape")), with: self, priority: .modal) { _ in
            heard += 1
            return .invoked
        }
        ledSteps([
            { self.right(80, 75) },
            { self.stroke("escape") },
            {
                XCTAssertNil(screen.openMenu)
                XCTAssertEqual(heard, 0)
                self.stroke("escape")
            },
            { XCTAssertEqual(heard, 1) },
        ])
    }
}
#endif
