@testable import LoomDesktop
@testable import LoomRenderer
import LoomCompiler
@testable import LoomCore
import LoomNavigation
import LoomUI
import XCTest

final class SwipeTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 300, height: 200) }
    private var now = 0.0

    private static let options = """
    leading: [["id": "read", "title": "Read"]],
    trailing: [["id": "pin", "title": "Pin"], ["id": "archive", "title": "Archive", "color": .red]]
    """

    private let reportsLift = Screen.reportsLift

    override func setUp() { Screen.reportsLift = true }
    override func tearDown() { Screen.reportsLift = reportsLift }

    private func open(_ source: String, state: [String: Value] = [:], rightToLeft: Bool = false, child: Screen? = nil) throws -> Screen {
        let screen = try make(source, state, rightToLeft: rightToLeft)
        now = 0
        screen.clock.uptime = { [unowned self] in self.now }
        if let child { screen.embedded = { $0 == "screen:child" ? child : nil } }
        pass(screen, 0)
        return screen
    }

    private func list(_ reveal: String = SwipeTests.options, rightToLeft: Bool = false) throws -> Screen {
        try open("""
        state gone = false
        on remove() { gone = true }
        ScrollView { List(spacing: 0) { for row in range(gone ? 0 : 20) key row {
            Rect().frame(height: 50).fillWidth().id("row" + str(row)).onTap { emit("tap", row) }.reveal(\(reveal)) { emit("swipe", row, action) }
        } } }
        """, rightToLeft: rightToLeft)
    }

    private func pass(_ screen: Screen, _ seconds: Double) {
        now += seconds
        screen.frame(size, scale: 1, time: now)
    }

    private func swipe(_ screen: Screen, _ y: CGFloat = 25, x: CGFloat = 150, by dx: Double, lift: Bool = true, settle: Bool = false) {
        for _ in 0..<10 {
            now += 0.05
            screen.scroll(CGPoint(x: x, y: y), dx: dx / 10, dy: 0, precise: true)
        }
        now += 0.2
        if lift { XCTAssertTrue(screen.lift()) }
        pass(screen, 0)
        if settle { pass(screen, 3) }
    }

    private func click(_ screen: Screen, _ x: CGFloat, _ y: CGFloat = 25) {
        screen.click(CGPoint(x: x, y: y))
        pass(screen, 0)
    }

    private func left(_ screen: Screen, _ row: Int = 0) -> CGFloat {
        let id = "row\(row)"
        return stride(from: CGFloat(0), to: 300, by: 1).first { x in screen.hit(CGPoint(x: x + 0.5, y: CGFloat(row) * 50 + 25)) { $0.style.id == id } != nil } ?? 300
    }

    private func edge(_ screen: Screen) -> CGFloat {
        stride(from: CGFloat(299), through: 0, by: -1).first { x in screen.hit(CGPoint(x: x + 0.5, y: 25)) { $0.style.id == "row0" } != nil } ?? -1
    }

    private func pageRow(_ screen: Screen) throws -> (offset: Double, isHeld: Bool) {
        let row = try XCTUnwrap(screen.painter.swipes.open)
        var reply = screen.hostedPage?.observe([.string("swipes"), .int(row.instance)])
        return (try XCTUnwrap(reply?.double()), reply?.byte() == 1)
    }

    private func isHeld(_ screen: Screen) -> Bool { (try? pageRow(screen).isHeld) == true }

    private func scrolled(_ screen: Screen) -> CGFloat { screen.hit(CGPoint(x: 150, y: 150)) { $0.kind == .scroll }?.element.scrollOffset.y ?? -1 }

    private func swipeInWindow(_ dx: Float, action: String) throws {
        DesktopStage.install()
        defer { Desktop.leaveStage() }
        let window = LoomViewWindow(size: size)
        let document = try LoomCompiler.compile("""
        state revealing = ""
        ZStack {
            if revealing == "" { Rect().frame(height: 1) }
            ScrollView { List(spacing: 0) { for row in range(20) key row {
                Rect().frame(height: 70).fillWidth().id("row" + str(row)).onTap { emit("tap") }.reveal(\(Self.options.replacingOccurrences(of: "\"Archive\"", with: "\"Add\""))) { emit("swipe", action) }
            } } }.fillWidth().fillHeight()
        }
        """)
        let view = LoomView(document: document, context: LoomUIContext(theme: .light, localize: { $0 }), frame: window.root.bounds, trust: .app)
        view.requiresHorizontalRevealStart = true
        view.onRevealChange = { [weak view] id in view?.runtime.set("revealing", .string(id ?? "")) }
        view.onEmit = { [weak self] name, args in self?.events.append(([name] + args.map(\.text)).joined(separator: " ")) }
        window.root.addSubview(view)
        view.updateNow()
        let stage = try DesktopStage(window, title: "Swipe")
        stage.show()
        stageFrames(size, 3, step: 0.01)
        LoomDesktopTests.scroll(150, 35, dx, 0, true)
        stageFrames(size, step: 0)
        _ = Desktop.window.lift()
        stageFrames(size, step: 0.5)
        let row = try pageRow(XCTUnwrap(view.surface as? Screen))
        let width = dx > 0 ? 64.0 : 120.0
        XCTAssertEqual(row.offset, dx > 0 ? width : -width, accuracy: 0.5)
        let x = dx > 0 ? Float(width / 2) : Float(size.width) - Float(width) + 25
        for kind: UInt32 in 0...2 { LoomDesktopTests.mouse(kind, x, 35, 0, 1, 0) }
        stageFrames(size, step: 0.5)
        XCTAssertEqual(events, ["swipe \(action)"])
    }

    func testReadAfterLiftingInAHostedList() throws { try swipeInWindow(80, action: "read") }
    func testPinAfterLiftingInAHostedList() throws { try swipeInWindow(-115, action: "pin") }

    private func reveal(_ screen: Screen, by dx: Float = 80, delay: Double? = 0.5) {
        hold(Desktop.screen, screen) { Desktop.screen = $0 }
        LoomDesktopTests.scroll(150, 25, dx, 0, true)
        if let delay { lift(screen, delay: delay) }
    }

    private func lift(_ screen: Screen, delay: Double = 0.5) {
        _ = Desktop.window.lift()
        pass(screen, delay)
    }

    private func withRow(_ below: String = "", options: String = #"[["id": choice, "title": "Read"]]"#, width: Int = 300, height: Int = 50,
                         reduceMotion: Bool = false, child: Screen? = nil, tappable: Bool = true) throws -> Screen {
        let tap = tappable ? #".onTap { emit("tap") }"# : ""
        let row = #"Rect().frame(width: \#(width), height: \#(height)).opacity(env.reduceMotion ? 1 : 0.9).id("row0")\#(tap).reveal(leading: \#(options)) { emit("swipe", action) }"#
        return try open("""
        state choice = "read"
        state name = "Hello"
        VStack(spacing: 0) {
            \(child == nil ? row : #"Media("screen:child").fillWidth().frame(height: 50)"#)
            \(below)
            Spacer()
        }.fillHeight().onDoubleTap { emit("double") }
        """, state: ["env.reduceMotion": .bool(reduceMotion)], child: child)
    }

    private func checkCursor(_ screen: Screen, line: UInt = #line) {
        screen.pointerCursor = { _ in "crosshair" }
        LoomDesktopTests.mouse(0, 100, 150, 0, 0, 0)
        XCTAssertEqual(screen.pointerCursorKind, CursorName.kind("crosshair"), line: line)
    }

    func testAWheelNotchDoesNotLoseTheTrackpadLift() throws {
        let screen = try list()
        reveal(screen, delay: nil)
        LoomDesktopTests.scroll(150, 25, 0, -1, false)
        lift(screen)
        var reply = screen.hostedPage?.observe([.string("swipes")])
        let page = try XCTUnwrap(reply?.values().flatMap(LoomRustSwipe.read))
        XCTAssertNil(page.held)
        XCTAssertFalse(try pageRow(screen).isHeld)
    }

    func testACancelledButtonCanBePressedAgain() throws {
        let screen = try list()
        reveal(screen, by: -100)
        LoomDesktopTests.mouse(1, 270, 25, 0, 1, 0)
        XCTAssertTrue(isHeld(screen))
        screen.settlePress()
        XCTAssertEqual(events, [])
        for kind: UInt32 in 1...2 { LoomDesktopTests.mouse(kind, 270, 25, 0, 1, 0) }
        pass(screen, 0)
        XCTAssertEqual(events, ["swipe 0 archive"])
    }

    func testACancelledLongPressDoesNotCancelRead() throws {
        let screen = try withRow(#"Rect().fillWidth().frame(height: 50).onLongPress { emit("hold") }"#)
        hold(Desktop.screen, screen) { Desktop.screen = $0 }
        LoomDesktopTests.mouse(1, 100, 75, 0, 1, 0)
        pass(screen, 1)
        XCTAssertEqual(events, ["hold"])
        screen.settlePress()
        reveal(screen)
        for kind: UInt32 in 1...2 { LoomDesktopTests.mouse(kind, 25, 25, 0, 1, 0) }
        XCTAssertEqual(events, ["hold", "swipe read"])
    }

    func testClosingAnOpenRowDoesNotPressIt() throws {
        for (x, embedded) in [(Float(150), false), (210, false), (210, true), (270, true)] {
            let child = embedded ? try open(#"Rect().fillWidth().fillHeight().onTap { emit("child") }"#) : nil
            let host = #"HStack(spacing: 0) { Rect().frame(width: 200, height: 50) Media("screen:child").frame(width: 100, height: 50) }"#
            let screen = try open("""
            ZStack(alignment: .topLeading) {
                Rect().fillWidth().fillHeight().onPress { emit("behind") }.onTap { emit("tap") }
                \(embedded ? host : "")
                Rect().frame(width: 180, height: 50).onPress { emit("press", pressed) }.reveal(\(Self.options)) { }
            }.fillWidth().fillHeight()
            """, child: child)
            reveal(screen)
            XCTAssertNotNil(screen.swipedRow)
            for kind: UInt32 in 1...2 { LoomDesktopTests.mouse(kind, x, 25, 0, 1, 0) }
            pass(screen, 1)
            XCTAssertFalse(screen.swipedRow?.isOpen == true)
            XCTAssertEqual(events, x == 270 ? ["child"] : [], "x = \(x)")
        }
    }

    func testASwipeButtonAfterAFieldPressReleasesTheCursor() throws {
        let field = #"TextField("Name", text: $name).fillWidth().frame(height: 50)"#
        for (menu, embedded) in [(false, false), (true, false), (true, true)] {
            let screen = try withRow(field)
            let parent = embedded ? try withRow(field, child: screen) : screen
            if !menu {
                hold(Desktop.screen, screen) { Desktop.screen = $0 }
                for kind: UInt32 in 1...2 { LoomDesktopTests.mouse(kind, 100, 75, 0, 1, 0) }
                XCTAssertTrue(Screen.pressesRustField)
            }
            reveal(parent)
            LoomDesktopTests.mouse(1, 25, 25, 0, 1, 0)
            XCTAssertTrue(isHeld(screen))
            if menu { for kind: UInt32 in 1...2 { LoomDesktopTests.mouse(kind, 100, 75, 1, 1, 0) } }
            XCTAssertEqual(parent.openMenu != nil, menu)
            LoomDesktopTests.mouse(2, 25, 25, 0, 1, 0)
            if menu { LoomDesktopTests.key(0, UInt32(try XCTUnwrap(Screen.keys.firstIndex(of: "escape"))), 0) }
            else {
                XCTAssertEqual(events, ["swipe read"])
                XCTAssertFalse(Screen.pressesRustField)
            }
            XCTAssertFalse(isHeld(screen))
            XCTAssertNil(parent.pressedChild)
            if embedded { XCTAssertEqual(events, []) }
            else { checkCursor(screen) }
        }
    }

    func testReopeningThePageDuringASwipeDoesNotStrandTheRow() throws {
        enum Phase: CaseIterable { case dragging, open, pressed, changed, replaced }
        let options = #"choice == "more" ? [["id": "read", "title": "Read"], ["id": "pin", "title": "Pin"]] : [["id": choice, "title": "Read"]]"#
        for phase in Phase.allCases {
            let screen = try withRow(options: options, tappable: phase != .replaced)
            let changes = phase == .changed || phase == .replaced
            if changes { screen.makeSwipeIcon = { [unowned self] _, _, _, _ in self.icon() } }
            reveal(screen, delay: phase == .dragging ? nil : 0.5)
            let page = try XCTUnwrap(screen.hostedPage?.handle)
            XCTAssertNotNil(screen.swipedRow)
            let oldIcon = screen.painter.swipes.open?.icons.first ?? nil
            if changes { XCTAssertEqual(oldIcon?.isPlaying, true) }
            if phase == .pressed {
                LoomDesktopTests.mouse(1, 25, 25, 0, 1, 0)
                XCTAssertTrue(isHeld(screen))
            }
            screen.runtime.trust = screen.runtime.trust == .app ? .user : .app
            if phase == .pressed || phase == .replaced { screen.runtime.set("choice", .string("pin")) }
            if phase == .changed { screen.runtime.set("choice", .string("more")) }
            pass(screen, 0.016)
            XCTAssertNotEqual(try XCTUnwrap(screen.hostedPage?.handle), page)
            if phase == .pressed { LoomDesktopTests.mouse(2, 25, 25, 0, 1, 0) }
            if phase == .dragging { lift(screen) } else { pass(screen, 0.5) }
            XCTAssertEqual(events, [])
            XCTAssertEqual(left(screen), phase == .open ? 64 : 0, accuracy: 0.5)
            if phase != .open { XCTAssertNil(screen.swipedRow) }
            if changes { XCTAssertEqual(oldIcon?.isPlaying, false) }
            if phase == .replaced {
                for kind: UInt32 in 1...2 { LoomDesktopTests.mouse(kind, 25, 25, 0, 1, 0) }
                XCTAssertEqual(events, [])
            }
        }
    }

    private func icon() -> LoomRevealIcon {
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 20, height: 20))
        return LoomRevealIcon(layer: layer, size: layer.frame.size, verticalOffset: 0) { _ in }
    }

    func testASingleFullSwipeUsesTheWidthWithIcons() throws {
        for replace in [false, true] {
            let screen = try withRow(options: #"[["id": choice, "title": "A", "animationGroup": "a"], ["id": choice + "B", "title": "B", "animationGroup": "b"]]"#, width: 200, height: 70)
            screen.makeSwipeIcon = { [unowned self] action, _, _, _ in action.hasPrefix("read") ? self.icon() : nil }
            reveal(screen, by: 130, delay: nil)
            XCTAssertNotNil(try XCTUnwrap(screen.painter.swipes.open).icons[0])
            if replace {
                screen.show(["choice": .string("pin")])
                pass(screen, 0.016)
                XCTAssertNil(try XCTUnwrap(screen.painter.swipes.open).icons[0])
            }
            XCTAssertEqual(events, [])
            lift(screen)
            XCTAssertEqual(events, replace ? [] : ["swipe read"])
            if replace { XCTAssertTrue(screen.swipedRow?.isOpen == true) }
        }
    }

    func testReplacingAnOptionWithoutAnIconAsksForTheNewIcon() throws {
        for (reduced, delay) in [(false, 0.5), (false, 0.016), (true, 0.0)] {
            let screen = try withRow(options: #"[["id": choice, "title": "A", "animationGroup": "status"]]"#, height: 70, reduceMotion: reduced)
            screen.makeSwipeIcon = { [unowned self] action, _, _, _ in action == "unread" ? self.icon() : nil }
            reveal(screen, delay: delay)
            XCTAssertNil(try XCTUnwrap(screen.painter.swipes.open).icons[0])
            screen.show(["choice": .string("unread")])
            pass(screen, 0.016)
            XCTAssertNotNil(try XCTUnwrap(screen.painter.swipes.open).icons[0])
            pass(screen, reduced ? 0 : 1)
            XCTAssertEqual(try pageRow(screen).offset, 56, accuracy: 0.5)
        }
    }

    func testTabReleaseWithAnOpenRowLetsTheCursorMove() throws {
        let screen = try open("""
        meta tabGroup = "tabs"
        meta tabGroupState = "group"
        state group = ["selected": 0, "reorder": false, "hidden": false]
        on tabSelect(index, dragged) { emit("select", index) }
        VStack(spacing: 0) {
            Rect().fillWidth().frame(height: 50).id("row").reveal(\(Self.options)) { }
            HStack(spacing: 0) {
                Rect().frame(width: 150, height: 48).id("tabs.item.a")
                Rect().frame(width: 150, height: 48).id("tabs.item.b")
            }.id("tabs").frame(width: 300, height: 48)
            Spacer()
        }.fillHeight()
        """)
        reveal(screen)
        XCTAssertNotNil(screen.swipedRow)
        LoomDesktopTests.mouse(1, 225, 75, 0, 1, 0)
        XCTAssertTrue(screen.rustHoldsTab)
        LoomDesktopTests.mouse(2, 225, 75, 0, 1, 0)
        XCTAssertFalse(screen.rustHoldsTab)
        XCTAssertEqual(events, ["select 1"])
        checkCursor(screen)
    }

    func testDoubleClickingASwipeButtonDoesNotDoubleTapItsParent() throws {
        let screen = try withRow(options: #"[["id": choice, "title": "Read", "closeOnUpdate": true]]"#)
        reveal(screen)
        for clicks: UInt32 in 1...2 {
            for kind: UInt32 in 1...2 { LoomDesktopTests.mouse(kind, 25, 25, 0, clicks, 0) }
        }
        XCTAssertEqual(events, ["swipe read"])
    }

    func testSecondaryReleaseReturnsToTheChildDuringASwipePress() throws {
        let child = try open(#"Rect().fillWidth().fillHeight().onTap { emit("child") }"#)
        let screen = try open("""
        ZStack(alignment: .topLeading) {
            Media("screen:child").frame(width: 50, height: 150)
            Rect().fillWidth().frame(height: 50).reveal(\(Self.options)) { emit("swipe", action) }
        }.fillWidth().fillHeight()
        """, child: child)
        reveal(screen)
        LoomDesktopTests.mouse(1, 25, 25, 0, 1, 0)
        XCTAssertTrue(isHeld(screen))
        LoomDesktopTests.mouse(1, 25, 100, 1, 1, 0)
        XCTAssertTrue(screen.hoveredChild === child)
        LoomDesktopTests.mouse(2, 150, 175, 1, 1, 0)
        XCTAssertNil(screen.hoveredChild)
        LoomDesktopTests.mouse(2, 25, 25, 0, 1, 0)
        XCTAssertEqual(events, ["swipe read"])
    }

    func testARowOpensOnlyWithAGestureThatStartsStraight() throws {
        let screen = try list(), point = CGPoint(x: 150, y: 25)
        screen.painter.swipes.needsHorizontalStart = true
        func wheel(_ dx: Double, _ dy: Double) {
            now += 0.02
            screen.scroll(point, dx: dx, dy: dy, precise: true)
        }
        wheel(-12, 1)
        for _ in 0..<8 { wheel(-20, 0) }
        pass(screen, 0)
        XCTAssertEqual(edge(screen), 299)
        XCTAssertFalse(screen.lift())
        for _ in 0..<8 { wheel(-20, 0) }
        pass(screen, 0)
        XCTAssertLessThan(edge(screen), 299)
        wheel(-10, 30)
        XCTAssertTrue(screen.painter.swipes.tracksReveal)
        XCTAssertTrue(screen.lift())
        pass(screen, 2)
        screen.painter.swipes.close()
        pass(screen, 2)
        wheel(0, 0)
        now += 1
        swipe(screen, by: -160)
        XCTAssertLessThan(edge(screen), 299)
    }

    func testAHostTurnsTheDirectionOfSwipes() throws {
        let screen = try list()
        screen.painter.swipes.isInverted = { false }
        swipe(screen, by: 160, lift: false)
        XCTAssertLessThan(edge(screen), 299)
        XCTAssertEqual(left(screen), 0)
        XCTAssertLessThan(try pageRow(screen).offset, 0)
        let samples = try open("""
        Rect().frame(width: 300, height: 50).id("row0").onSwipeDrag(leading: true, trailing: true) { emit("drag", phase, translation) }
        """)
        samples.painter.swipes.isInverted = { false }
        swipe(samples, by: 100)
        XCTAssertEqual(events.last, "drag ended -100")
    }

    func testTheHostHearsTheWheelOfASwipedRowOnly() throws {
        let screen = try list()
        var heard: [Double] = []
        screen.claimedWheel = { point, wheel in
            XCTAssertEqual(point, CGPoint(x: 150, y: 25))
            heard.append(wheel.dx)
        }
        screen.scroll(CGPoint(x: 150, y: 25), dx: 0, dy: -10, precise: true)
        now += 1
        XCTAssertEqual(heard, [])
        swipe(screen, by: -160)
        XCTAssertEqual(heard, Array(repeating: -16, count: 10))
    }

    func testAHostSeesClosesAndForbidsAnOpenRow() throws {
        let screen = try list()
        XCTAssertFalse(screen.holdsSwipedRow)
        swipe(screen, by: -160)
        XCTAssertTrue(screen.holdsSwipedRow && left(screen) == 0 && edge(screen) < 299)
        screen.closeSwipedRow()
        pass(screen, 2)
        XCTAssertFalse(screen.holdsSwipedRow)
        XCTAssertEqual(edge(screen), 299)
        var asked: [CGFloat] = []
        screen.allowsSwipe = { asked.append($0); return $0 > 0 }
        swipe(screen, by: -160, lift: false)
        XCTAssertFalse(screen.holdsSwipedRow)
        swipe(screen, by: 160)
        XCTAssertTrue(screen.holdsSwipedRow)
        XCTAssertEqual(Set(asked), [-1, 1])
    }

    func testAHostHearsWhichRowIsOpenAndDrawsItsOwnIcons() throws {
        let screen = try list()
        var shown: [String?] = [], playing: [String] = [], sides: [CGFloat] = []
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 20, height: 20))
        screen.onSwipedRowChange = { shown.append($0) }
        screen.makeSwipeIcon = { action, color, side, _ in
            guard action == "pin" else { return nil }
            sides.append(side)
            XCTAssertEqual(color.components?.count, 4)
            return LoomRevealIcon(layer: layer, size: CGSize(width: 20, height: 20), verticalOffset: 0) { playing.append("\(action) \($0)") }
        }
        swipe(screen, by: -100, lift: false)
        XCTAssertEqual(screen.swipedRow.map { [$0.isOpen, $0.isTracked] }, [true, true])
        XCTAssertEqual(screen.swipedRow?.id, "row0")
        XCTAssertTrue(screen.lift())
        pass(screen, 1)
        XCTAssertEqual(screen.swipedRow.map { [$0.isOpen, $0.isTracked] }, [true, false])
        XCTAssertEqual(shown, ["row0"])
        XCTAssertEqual(playing, ["pin true"])
        XCTAssertGreaterThan(try XCTUnwrap(sides.first), 0)
        let icons = try XCTUnwrap(screen.painter.swipes.open).icons
        XCTAssertEqual(icons.map { $0 == nil }, [false, true])
        XCTAssertNotNil(screen.painter.swipes.picture(named: try XCTUnwrap(icons[0]).name))
        screen.closeSwipedRow()
        pass(screen, 2)
        XCTAssertNil(screen.swipedRow)
        XCTAssertEqual(shown, ["row0", nil])
        XCTAssertEqual(playing, ["pin true", "pin false"])
    }

    func testTheWheelFindsTheScrollViewUncoveredWhenASwipeClosesImmediately() throws {
        let screen = try open("""
        VStack(spacing: 0) {
            ScrollView { Rect().frame(height: 600).fillWidth() }
                .frame(height: 100).fillWidth().opacity(env.reduceMotion ? 1 : 0.9).id("row0")
                .reveal(\(Self.options)) { emit("swipe", action) }
            Spacer()
        }
        """, state: ["env.reduceMotion": .bool(true)])
        let point = CGPoint(x: 270, y: 25)
        let view = try XCTUnwrap(screen.hit(point) { $0.kind == .scroll }?.element)
        XCTAssertGreaterThan(view.maxScrollOffset, 0)
        swipe(screen, by: -100, settle: true)
        XCTAssertNil(screen.hit(point) { $0.kind == .scroll })
        XCTAssertEqual(view.scrollOffset.y, 0)
        screen.scroll(point, dx: 0, dy: -30, precise: false)
        XCTAssertTrue(screen.hit(point) { $0.kind == .scroll }?.element === view)
        XCTAssertGreaterThan(view.scrollOffset.y, 0)
    }

    func testTheWheelSkipsTheScrollViewMovedAwayWhenASwipeClosesImmediately() throws {
        let screen = try open("""
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                Rect().frame(width: 150, height: 100)
                ScrollView { Rect().frame(height: 600).fillWidth() }.frame(width: 150, height: 100)
            }.frame(width: 300, height: 100).opacity(env.reduceMotion ? 1 : 0.9)
                .reveal(\(Self.options)) { emit("swipe", action) }
            Spacer()
        }
        """, state: ["env.reduceMotion": .bool(true)])
        let point = CGPoint(x: 90, y: 25)
        XCTAssertNil(screen.hit(point) { $0.kind == .scroll })
        swipe(screen, by: -100, settle: true)
        let view = try XCTUnwrap(screen.hit(point) { $0.kind == .scroll }?.element)
        XCTAssertGreaterThan(view.maxScrollOffset, 0)
        screen.scroll(point, dx: 0, dy: -30, precise: false)
        XCTAssertNil(screen.hit(point) { $0.kind == .scroll })
        XCTAssertEqual(view.scrollOffset.y, 0)
    }

    func testReducedMotionOpensTheRowAtOnce() throws {
        let source = "VStack(spacing: 0) { Rect().frame(height: 50).fillWidth().opacity(env.reduceMotion ? 1 : 0.9).id(\"row0\").reveal(\(Self.options)) { emit(\"swipe\", action) } Spacer() }"
        for reduced in [false, true] {
            let screen = try open(source, state: ["env.reduceMotion": .bool(reduced)])
            swipe(screen, by: -100)
            let atOnce = left(screen, 0), right = edge(screen)
            pass(screen, 3)
            XCTAssertEqual(atOnce, left(screen, 0))
            XCTAssertEqual(right == edge(screen), reduced)
        }
    }

    func testARowsOptionsFollowItsAnimatedPlace() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString), icons = folder.appendingPathComponent("icons")
        try FileManager.default.createDirectory(at: icons, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        try "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"24\" height=\"24\"><path d=\"M0 0h24v24H0z\"/></svg>".write(to: icons.appendingPathComponent("pin.svg"), atomically: true, encoding: .utf8)
        let file = folder.appendingPathComponent("row.loom")
        try """
        state gone = false
        VStack(spacing: 0) {
            Rect().frame(height: gone ? 0 : 100).fillWidth()
            Rect().frame(height: 50).fillWidth().animation(duration: 1, curve: "linear")
                .reveal(trailing: [["id": "pin", "title": "Pin", "icon": "pin"]]) { emit("swipe", action) }
            Spacer()
        }
        """.write(to: file, atomically: true, encoding: .utf8)
        let screen = try Screen(Options([file.path, "--icons", icons.path, "--size", "300x200"]))
        now = 0
        screen.clock.uptime = { [unowned self] in self.now }
        func drawn() throws -> CGRect { var r = screen.hostedPage?.observe([.string("rowIcon"), .string("pin")]); return try XCTUnwrap(r?.rect()) }
        pass(screen, 0)
        swipe(screen, 125, by: -100, settle: true)
        let rest = try drawn()
        XCTAssertFalse(rest.isNull)
        screen.change(0) { $0.set("gone", .bool(true)) }
        pass(screen, 0)
        pass(screen, 0.5)
        XCTAssertEqual(try drawn().minY, rest.minY - 50, accuracy: 0.5)
        pass(screen, 1)
        XCTAssertEqual(try drawn().minY, rest.minY - 100, accuracy: 0.5)
    }

    func testASwipeShowsTheOptionsAndAClickRunsOneOnce() throws {
        let screen = try list()
        swipe(screen, by: -100, settle: true)
        XCTAssertEqual(left(screen), 0)
        XCTAssertNil(screen.hit(CGPoint(x: 290, y: 25)) { $0.style.id == "row0" })
        XCTAssertEqual(events, [])
        click(screen, 270)
        click(screen, 270)
        XCTAssertEqual(events, ["swipe 0 archive"])
        pass(screen, 3)
        XCTAssertNotNil(screen.hit(CGPoint(x: 290, y: 25)) { $0.style.id == "row0" })
        click(screen, 270)
        XCTAssertEqual(events, ["swipe 0 archive", "tap 0"])
    }

    private func checkBusyRow(initiallyBusy: Bool) throws {
        let screen = try open("""
        state pending = \(initiallyBusy)
        ScrollView { List(spacing: 0) { for row in range(20) key row {
            Rect().frame(height: 50).fillWidth().id("row" + str(row)).reveal(\(Self.options)) { emit("swipe", row, action) }.busy(pending)
        } } }
        """)
        swipe(screen, by: -100, settle: true)
        if !initiallyBusy {
            screen.runtime.set("pending", .bool(true))
            pass(screen, 0)
        }
        XCTAssertNil(screen.hit(CGPoint(x: 290, y: 25)) { $0.style.id == "row0" })
        click(screen, 270)
        XCTAssertTrue(events.isEmpty)
        screen.runtime.set("pending", .bool(false))
        pass(screen, 0)
        click(screen, 270)
        XCTAssertEqual(events, ["swipe 0 archive"])
    }

    func testABusyRowDoesNotRunItsSwipeAction() throws { try checkBusyRow(initiallyBusy: false) }
    func testABusyRowOpensAndItsButtonWaitsForTheWork() throws { try checkBusyRow(initiallyBusy: true) }

    func testAShortSlowSwipeClosesAndAFlickOpens() throws {
        let screen = try list()
        swipe(screen, by: 20, settle: true)
        XCTAssertEqual(left(screen), 0)
        for _ in 0..<4 {
            now += 0.01
            screen.scroll(CGPoint(x: 150, y: 25), dx: 5, dy: 0, precise: true)
        }
        XCTAssertTrue(screen.lift())
        pass(screen, 3)
        XCTAssertGreaterThan(left(screen), 40)
        XCTAssertEqual(events, [])
    }

    func testAFullSwipeRunsTheOutermostOptionOnlyWhenTheFingersLift() throws {
        let screen = try list()
        swipe(screen, by: -260, lift: false)
        pass(screen, 5)
        XCTAssertEqual(events, [])
        XCTAssertTrue(screen.lift())
        XCTAssertFalse(screen.lift())
        XCTAssertEqual(events, ["swipe 0 archive"])
        pass(screen, 3)
        swipe(screen, by: 260)
        XCTAssertEqual(events, ["swipe 0 archive", "swipe 0 read"])
        pass(screen, 3)
        for cancel in [{ screen.exit() }, screen.cancelScroll] {
            swipe(screen, by: -260, lift: false)
            cancel()
            XCTAssertFalse(screen.lift())
            pass(screen, 3)
            XCTAssertEqual(events.count, 2)
        }
    }

    func testAFillingOptionSlidesTheRowOutAndBringsItBack() throws {
        let screen = try list("trailing: [[\"id\": \"archive\", \"title\": \"Archive\", \"fill\": true]]")
        swipe(screen, by: -260)
        XCTAssertEqual(events, ["swipe 0 archive"])
        for _ in 0..<20 { pass(screen, 0.05) }
        XCTAssertNil(screen.hit(CGPoint(x: 5, y: 25)) { $0.style.id == "row0" })
        for _ in 0..<80 { pass(screen, 0.05) }
        XCTAssertNotNil(screen.hit(CGPoint(x: 290, y: 25)) { $0.style.id == "row0" })
        XCTAssertEqual(events.count, 1)
    }

    func testAClickOnTheWideButtonOfAReturningRowRunsThatButton() throws {
        let screen = try list()
        swipe(screen, by: -260, lift: false)
        screen.scroll(CGPoint(x: 150, y: 25), dx: 130, dy: 0, precise: true)
        now += 0.1
        XCTAssertTrue(screen.lift())
        XCTAssertEqual(events, [])
        pass(screen, 1.0 / 120)
        click(screen, 182.75)
        XCTAssertEqual(events, ["swipe 0 archive"])
    }

    func testTheNumbersOfThePageMoveBothPlacesOfAViewWithItsSwipedRow() throws {
        let screen = try open(#"ZStack { Spinner().frame(width: 60, height: 30).padding(leading: 8).scale(1.2) }.frame(height: 60).reveal(leading: [["id": "read", "title": "Read"]]) { }"#)
        let leaf = try XCTUnwrap(screen.runtime.root?.children.first), resting = (screen.window(leaf).tx, screen.layer(leaf).tx)
        swipe(screen, screen.size.height / 2, by: 120, settle: true)
        XCTAssertEqual([screen.window(leaf).tx - resting.0, screen.layer(leaf).tx - resting.1].map { $0.rounded() }, [64, 64])
    }

    func testAFillingOptionSlidesFromTheMomentOfTheClick() throws {
        let screen = try list("trailing: [[\"id\": \"archive\", \"title\": \"Archive\", \"fill\": true]]")
        hold(Desktop.screen, screen) { Desktop.screen = $0 }
        LoomDesktopTests.scroll(150, 25, -100, 0, true)
        XCTAssertTrue(Desktop.window.lift())
        pass(screen, 3)
        let open = edge(screen)
        XCTAssertTrue((200..<290).contains(open))
        LoomDesktopTests.mouse(1, 270, 25, 0, 1, 0)
        XCTAssertTrue(try pageRow(screen).isHeld)
        now += 2
        LoomDesktopTests.mouse(2, 270, 25, 0, 1, 0)
        XCTAssertFalse(try pageRow(screen).isHeld)
        pass(screen, 0)
        XCTAssertEqual(events, ["swipe 0 archive"])
        XCTAssertEqual(edge(screen), open)
        pass(screen, 0.1)
        XCTAssertLessThan(edge(screen), open)
    }

    func testTheFirstMovementLocksTheAxis() throws {
        let screen = try list()
        let p = CGPoint(x: 150, y: 25)
        screen.scroll(p, dx: 2, dy: -10, precise: true)
        now += 0.02
        screen.scroll(p, dx: 80, dy: 0, precise: true)
        XCTAssertFalse(screen.lift())
        XCTAssertEqual(scrolled(screen), 10)
        XCTAssertEqual(left(screen), 0)
        now += 1
        screen.scroll(p, dx: 40, dy: -2, precise: true)
        now += 0.02
        screen.scroll(p, dx: 0, dy: -50, precise: true)
        XCTAssertEqual(left(screen), 40)
        XCTAssertEqual(scrolled(screen), 10)
        now += 5
        screen.scroll(p, dx: 5, dy: -50, precise: true)
        XCTAssertEqual(left(screen), 45)
        XCTAssertTrue(screen.lift())
    }

    func testAMouseWheelAndAMouseDragDoNotMoveTheRow() throws {
        let screen = try list()
        screen.scroll(CGPoint(x: 150, y: 25), dx: 120, dy: 0, precise: false)
        XCTAssertFalse(screen.lift())
        screen.down(CGPoint(x: 50, y: 25), button: 0, clicks: 1, modifiers: 0)
        screen.move(CGPoint(x: 200, y: 25), held: true)
        screen.up(CGPoint(x: 200, y: 25), button: 0, clicks: 1, modifiers: 0)
        pass(screen, 0)
        XCTAssertEqual(left(screen), 0)
        XCTAssertEqual(events, [])
    }

    func testAClickAScrollEscapeAndAnotherRowCloseTheOpenOne() throws {
        let screen = try list()
        let closers: [(Screen) -> Void] = [
            { self.click($0, 200) },
            { $0.scroll(CGPoint(x: 150, y: 125), dx: 0, dy: -1, precise: false) },
            { XCTAssertTrue($0.takes("escape", modifiers: 0)) },
            { $0.key("escape", modifiers: 0) },
        ]
        for close in closers {
            screen.scroll(CGPoint(x: 150, y: 125), dx: 0, dy: 100, precise: false)
            swipe(screen, by: 60, settle: true)
            XCTAssertGreaterThan(left(screen), 40)
            close(screen)
            pass(screen, 3)
            XCTAssertLessThan(left(screen), 1)
        }
        XCTAssertEqual(events, [])
        XCTAssertFalse(screen.takes("escape", modifiers: 0))
        swipe(screen, by: 60, settle: true)
        swipe(screen, 75, by: 60, settle: true)
        XCTAssertEqual(left(screen), 0)
        XCTAssertGreaterThan(left(screen, 1), 40)
        click(screen, 200, 125)
        XCTAssertEqual(events, ["tap 2"])
    }

    func testRightToLeftMirrorsTheSides() throws {
        let screen = try list(rightToLeft: true)
        swipe(screen, by: 260, settle: true)
        swipe(screen, by: -260)
        XCTAssertEqual(events, ["swipe 0 archive", "swipe 0 read"])
        pass(screen, 3)
        swipe(screen, by: 100, settle: true)
        click(screen, 30)
        XCTAssertEqual(events.last, "swipe 0 archive")
    }

    func testARemovedOrDisabledRowDropsItsSwipe() throws {
        let screen = try list()
        swipe(screen, by: 60)
        screen.send("remove")
        pass(screen, 0)
        XCTAssertFalse(screen.takes("escape", modifiers: 0))
        let disabled = try open("Rect().frame(width: 300, height: 50).disabled(true).reveal(\(Self.options)) { emit(\"swipe\", action) }")
        disabled.scroll(CGPoint(x: 150, y: 25), dx: 60, dy: 0, precise: true)
        XCTAssertFalse(disabled.lift())
    }

    func testAHiddenContainerDropsTheSwipeOfItsRow() throws {
        let screen = try open("""
        state gone = false
        on hide() { gone = true }
        VStack(spacing: 0) {
            VStack { Rect().frame(height: 50).fillWidth().reveal(\(Self.options)) { emit("swipe", action) } }.hidden(gone)
            Spacer()
        }
        """)
        swipe(screen, by: -100)
        screen.send("hide")
        pass(screen, 0)
        XCTAssertFalse(screen.takes("escape", modifiers: 0))
    }

    func testAnEdgeLeavesTheMiddleOfTheRowAlone() throws {
        let screen = try list(Self.options + ", edge: 60")
        screen.scroll(CGPoint(x: 150, y: 25), dx: 60, dy: 0, precise: true)
        XCTAssertFalse(screen.lift())
        now += 1
        swipe(screen, x: 20, by: 60, settle: true)
        XCTAssertGreaterThan(left(screen), 40)
    }

    private static let swipeView = #"Rect().frame(width: 300, height: 200).onSwipe { emit("page", direction) }"#
    private static let scrollingSwipeView = #"ScrollView { Rect().frame(width: 300, height: 600).onSwipe { emit("page", direction) } }"#

    func testOnSwipeRunsOnceWhenTheFingersLift() throws {
        for (rightToLeft, first) in [(false, -1), (true, 1)] {
            let screen = try open(Self.swipeView, rightToLeft: rightToLeft)
            swipe(screen, by: 40)
            XCTAssertEqual(events, [])
            swipe(screen, by: 60)
            swipe(screen, by: -60)
            XCTAssertEqual(events, ["page \(first)", "page \(-first)"])
        }
    }

    func testANewTouchReleasesThePreviousAxisLockBeforeTheFirstDelta() throws {
        let screen = try open(Self.scrollingSwipeView)
        let p = CGPoint(x: 150, y: 25)
        screen.scroll(p, dx: 0, dy: -30, precise: true)
        var axis = screen.hostedPage?.observe([.string("wheelAxis")])
        XCTAssertEqual(axis?.text(), "vertical")

        now += 0.01
        screen.cancelScroll()
        screen.scroll(p, dx: -120, dy: 0, precise: true)
        XCTAssertTrue(screen.lift())
        XCTAssertEqual(events, ["page 1"])
    }

    func testANewTouchDiscardsTheUnfinishedSwipeBeforeStartingAnother() throws {
        let screen = try open(Self.swipeView)
        let p = CGPoint(x: 150, y: 25)
        screen.scroll(p, dx: -120, dy: 0, precise: true)
        XCTAssertTrue(events.isEmpty)

        now += 0.01
        screen.cancelScroll()
        screen.scroll(p, dx: 120, dy: 0, precise: true)
        XCTAssertTrue(screen.lift())
        XCTAssertEqual(events, ["page -1"])
    }

    func testMomentumAfterLiftDoesNotSwipeButTheNextTouchDoes() throws {
        let screen = try open(Self.swipeView)
        let p = CGPoint(x: 150, y: 25)
        screen.cancelScroll()
        screen.scroll(p, dx: -120, dy: 0, precise: true)
        XCTAssertTrue(screen.lift())
        XCTAssertEqual(events, ["page 1"])

        now += 0.01
        XCTAssertFalse(screen.glide(p, dx: -120, dy: 0))
        XCTAssertEqual(events, ["page 1"])

        now += 0.01
        screen.cancelScroll()
        screen.scroll(p, dx: 120, dy: 0, precise: true)
        XCTAssertTrue(screen.lift())
        XCTAssertEqual(events, ["page 1", "page -1"])
    }

    func testACancelledSwipeLetsTheNextGestureScrollImmediately() throws {
        let screen = try open(Self.scrollingSwipeView)
        let p = CGPoint(x: 150, y: 25)
        screen.scroll(p, dx: 60, dy: 0, precise: true)
        screen.cancelScroll()
        screen.scroll(p, dx: 0, dy: -30, precise: true)
        _ = screen.lift()
        XCTAssertEqual(scrolled(screen), 30)
        XCTAssertEqual(events, [])
        now += 1
        swipe(screen, by: -60)
        XCTAssertEqual(events, ["page 1"])
    }

    func testACancelledPageTurnCannotSettleLater() throws {
        let screen = try open("""
        state page = 0
        Pager(selection: $page) { Rect()\nRect() }.frame(width: 300, height: 200).onChange { emit("page", newValue) }
        """)
        let p = CGPoint(x: 150, y: 25)
        let pager = try XCTUnwrap(screen.hit(p) { $0.isPager }?.element)
        screen.scroll(p, dx: -180, dy: 0, precise: true)
        XCTAssertEqual(pager.scrollOffset.x, 180)
        screen.cancelScroll()
        XCTAssertEqual(pager.scrollOffset.x, 0)
        XCTAssertEqual(pager.pagerKeep, -1)
        pass(screen, 1)
        XCTAssertEqual(events, [])
        screen.scroll(p, dx: -180, dy: 0, precise: true)
        XCTAssertTrue(screen.lift())
        XCTAssertEqual(events, ["page 1"])
    }

    func testACancelledScrollHasNoGlideOwner() throws {
        let screen = try list()
        let p = CGPoint(x: 150, y: 25)
        screen.scroll(p, dx: 0, dy: -30, precise: true)
        screen.cancelScroll()
        XCTAssertFalse(screen.glide(p, dx: 0, dy: -10))
        XCTAssertEqual(scrolled(screen), 30)
    }

    func testAnEmbeddedSwipeDragIsCancelledOnlyOnce() throws {
        let child = try open("""
        Rect().fillWidth().fillHeight().onSwipeDrag(leading: true) { emit("drag", phase, translation) }
        """)
        let window = try open(#"Media("screen:child").fillWidth().fillHeight()"#, child: child)
        let p = CGPoint(x: 150, y: 25)
        window.scroll(p, dx: 60, dy: 0, precise: true)
        window.cancelScroll()
        window.cancelScroll()
        window.scroll(p, dx: 30, dy: 0, precise: true)
        XCTAssertTrue(window.lift())
        XCTAssertEqual(events, ["drag began 0", "drag changed 60", "drag cancelled 60", "drag began 0", "drag changed 30", "drag ended 30"])
    }

    func testAnOptionPressedInAScreenThatWentAwayDoesNotRun() throws {
        for gone in [false, true] {
            let child = try list()
            let window = try open("state gone = false\nMedia(\"screen:child\").frame(width: 300, height: 200).hidden(gone)", child: child)
            swipe(window, by: -100, settle: true)
            window.down(CGPoint(x: 270, y: 25), button: 0, clicks: 1, modifiers: 0)
            XCTAssertTrue(isHeld(child))
            window.show(["gone": .bool(gone)])
            pass(window, 0.1)
            XCTAssertEqual(!isHeld(child), gone)
            window.up(CGPoint(x: 270, y: 25), button: 0, clicks: 1, modifiers: 0)
            XCTAssertEqual(events, gone ? [] : ["swipe 0 archive"])
        }
    }

    func testOnSwipeDragReportsItsPhases() throws {
        for (width, progress) in [(CGFloat(300), "0.1"), (150, "0.2")] {
            let screen = try open("""
            Rect().fillWidth().frame(height: 200).onSwipeDrag(leading: true) { emit("drag", phase, progress, translation) }
            """)
            let p = CGPoint(x: 50, y: 25)
            screen.scroll(p, dx: -30, dy: 0, precise: true)
            XCTAssertFalse(screen.lift())
            now += 1
            screen.scroll(p, dx: 30, dy: 0, precise: true)
            screen.frame(CGSize(width: width, height: 200), scale: 1, time: now)
            XCTAssertEqual(screen.runtime.root.frame.width, width)
            screen.scroll(p, dx: 45, dy: 0, precise: true)
            XCTAssertTrue(screen.lift())
            screen.scroll(p, dx: 30, dy: 0, precise: true)
            screen.exit()
            XCTAssertEqual(events, ["drag began 0 0", "drag changed 0.1 30", "drag changed 0.25 75", "drag ended 0.25 75", "drag began 0 0", "drag changed \(progress) 30", "drag cancelled \(progress) 30"])
        }
    }

    func testAssistiveClientsGetTheOptionsAsActions() throws {
        let screen = try open("""
        Rect().frame(width: 300, height: 50).onTap { emit("tap") }.accessibility("Chat").accessibilityAction(["Pin"]) { emit("own", action) }
            .reveal(\(Self.options)) { emit("swipe", action) }
        """)
        let node = try XCTUnwrap(screen.accessNodes().first)
        XCTAssertEqual(node.names, ["Read", "Archive", "Pin"])
        for index in node.names.indices { screen.perform(node, .named, value: Double(index), text: "") }
        XCTAssertEqual(events, ["swipe read", "swipe archive", "own 0"])
    }

    func testAnOldSwipeActionCannotRunItsReplacementWithTheSameTitle() throws {
        let screen = try open("""
        state readID = "read"
        Rect().frame(width: 300, height: 50).onTap { }.accessibility("Chat")
            .reveal(leading: [["id": readID, "title": "Read"]]) { emit("swipe", action) }
        """)
        let old = try XCTUnwrap(screen.accessNodes().first)
        screen.runtime.set("readID", .string("readAll"))
        pass(screen, 0)
        let current = try XCTUnwrap(screen.accessNodes().first)
        XCTAssertTrue(old.element === current.element)
        XCTAssertEqual(old.names, ["Read"])
        XCTAssertEqual(current.names, old.names)
        screen.perform(old, .named, value: 0, text: "")
        XCTAssertTrue(events.isEmpty)
        screen.perform(current, .named, value: 0, text: "")
        XCTAssertEqual(events, ["swipe readAll"])
    }

    func testASecondPressBeforeTheNextFrameCannotRunAnotherSwipeActionWithTheSameTitle() throws {
        let screen = try open("""
        state readID = "read"
        Rect().frame(width: 300, height: 50).onTap { }.accessibility("Chat")
            .reveal(leading: [["id": readID, "title": "Read"]]) { emit("swipe", action); readID = "readAll" }
        """)
        let node = try XCTUnwrap(screen.accessNodes().first)
        for _ in 0..<2 { screen.perform(node, .named, value: 0, text: "") }
        XCTAssertEqual(events, ["swipe read"])
        screen.perform(try XCTUnwrap(screen.accessNodes().first), .named, value: 0, text: "")
        XCTAssertEqual(events, ["swipe read", "swipe readAll"])
    }

    func testTheViewsInARowOfferItsSwipeActions() throws {
        let screen = try open("""
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                Text("Alice")
                Rect().frame(width: 40, height: 40).onTap { emit("call") }.accessibility("Call").accessibilityAction(["Pin"]) { emit("own", action) }
                Rect().frame(width: 40, height: 40).onTap { }.disabled(true).accessibility("Video")
            }
            .frame(width: 300, height: 50).reveal(\(Self.options)) { emit("swipe", action) }
            Text("Footer")
        }
        """)
        let nodes = screen.accessNodes()
        XCTAssertEqual(nodes.map(\.label), ["Alice", "Call", "Video", "Footer"])
        XCTAssertEqual(nodes.map(\.names), [["Read", "Pin", "Archive"], ["Read", "Archive", "Pin"], ["Read", "Pin", "Archive"], []])
        screen.perform(nodes[0], .named, value: 1, text: "")
        for index in nodes[1].names.indices { screen.perform(nodes[1], .named, value: Double(index), text: "") }
        screen.perform(nodes[2], .named, value: 0, text: "")
        XCTAssertEqual(events, ["swipe pin", "swipe read", "swipe archive", "own 0", "swipe read"])
    }

    func testADisabledViewLeavesTheSwipeToItsContainer() throws {
        let screen = try open("""
        VStack {
            Rect().frame(width: 200, height: 100).disabled(true).onSwipe { emit("child", direction) }
        }.frame(width: 300, height: 200).onSwipe { emit("parent", direction) }
        """)
        swipe(screen, 50, x: 100, by: -80)
        XCTAssertEqual(events, ["parent 1"])
    }
}
