@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomNavigation
@testable import LoomCore
import LoomUI
import XCTest

final class SwipeTests: ScreenTestCase {
    override var size: CGSize { CGSize(width: 300, height: 200) }

    private static let options = """
    leading: [["id": "read", "title": "Read"]],
    trailing: [["id": "pin", "title": "Pin"], ["id": "archive", "title": "Archive", "color": .red]]
    """

    private let rows = """
    ScrollView { List(spacing: 0) { for row in range(20) key row {
        Rect().frame(height: 50).fillWidth().id("row" + str(row)).reveal(\(SwipeTests.options)) { emit("swipe", row, action) }
    } } }
    """

    private func withRow(_ options: String, width: Int = 200, reduceMotion: Bool = false) throws -> Screen {
        try open("""
        state choice = "read"
        VStack(spacing: 0) {
            Rect().frame(width: \(width), height: 70).opacity(env.reduceMotion ? 1 : 0.9).reveal(leading: \(options)) { emit("swipe", action) }
            Spacer()
        }.fillHeight()
        """, ["env.reduceMotion": .bool(reduceMotion)])
    }

    private func icon(_ play: @escaping (Bool) -> Void = { _ in }) -> LoomRevealIcon {
        let layer = SimpleLayer(frame: CGRect(x: 0, y: 0, width: 20, height: 20))
        return LoomRevealIcon(layer: layer, size: layer.frame.size, verticalOffset: 0, setPlaying: play)
    }

    private func led(_ screen: Screen, _ steps: [Options.Step]) throws { _ = try pictureData(screen, steps: steps) }

    func testAHostHearsWhichRowIsOpenAndDrawsItsOwnIcons() throws {
        let screen = try open(rows)
        var shown: [String?] = [], playing: [String] = [], sides: [CGFloat] = []
        screen.onSwipedRowChange = { shown.append($0) }
        screen.makeSwipeIcon = { [unowned self] action, color, side, _ in
            guard action == "pin" else { return nil }
            sides.append(side)
            XCTAssertEqual(color.components?.count, 4)
            return self.icon { playing.append("\(action) \($0)") }
        }
        try led(screen, [.swipe(150, 25, -100), .wait(1)])
        XCTAssertEqual(screen.swipedRow.map { [$0.isOpen, $0.isTracked] }, [true, false])
        XCTAssertEqual(screen.swipedRow?.id, "row0")
        XCTAssertEqual(shown, ["row0"])
        XCTAssertEqual(playing, ["pin true"])
        XCTAssertGreaterThan(try XCTUnwrap(sides.first), 0)
        let icons = try XCTUnwrap(screen.painter.swipes.open).icons
        XCTAssertEqual(icons.map { $0 == nil }, [false, true])
        XCTAssertNotNil(screen.painter.swipes.picture(named: try XCTUnwrap(icons[0]).name))
        screen.closeSwipedRow()
        try led(screen, [.wait(2)])
        XCTAssertNil(screen.swipedRow)
        XCTAssertEqual(shown, ["row0", nil])
        XCTAssertEqual(playing, ["pin true", "pin false"])
    }

    func testASingleFullSwipeUsesTheWidthWithIcons() throws {
        for replace in [false, true] {
            let screen = try withRow(#"[["id": choice, "title": "A", "animationGroup": "a"], ["id": choice + "B", "title": "B", "animationGroup": "b"]]"#)
            screen.makeSwipeIcon = { [unowned self] action, _, _, _ in action.hasPrefix("read") ? self.icon() : nil }
            try led(screen, [.scroll(100, 25, 130, 0)])
            XCTAssertNotNil(try XCTUnwrap(screen.painter.swipes.open).icons[0])
            if replace {
                screen.show(["choice": .string("pin")])
                try led(screen, [.wait(0.016)])
                XCTAssertNil(try XCTUnwrap(screen.painter.swipes.open).icons[0])
            }
            XCTAssertEqual(events, [])
            try led(screen, [.swipe(100, 25, 0), .wait(0.5)])
            XCTAssertEqual(events, replace ? [] : ["swipe read"])
            if replace { XCTAssertTrue(screen.swipedRow?.isOpen == true) }
        }
    }

    func testReplacingAnOptionWithoutAnIconAsksForTheNewIcon() throws {
        for reduced in [false, true] {
            let screen = try withRow(#"[["id": choice, "title": "A", "animationGroup": "status"]]"#, width: 300, reduceMotion: reduced)
            screen.makeSwipeIcon = { [unowned self] action, _, _, _ in action == "unread" ? self.icon() : nil }
            try led(screen, [.swipe(150, 25, 80), .wait(0.5)])
            XCTAssertNil(try XCTUnwrap(screen.painter.swipes.open).icons[0])
            screen.show(["choice": .string("unread")])
            try led(screen, [.wait(0.016)])
            XCTAssertNotNil(try XCTUnwrap(screen.painter.swipes.open).icons[0])
        }
    }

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
        var emitted: [String] = []
        view.onEmit = { name, args in emitted.append(([name] + args.map(\.text)).joined(separator: " ")) }
        window.root.addSubview(view)
        view.updateNow()
        let stage = try DesktopStage(window, title: "Swipe")
        stage.show()
        let width: Float = dx > 0 ? 64 : 120
        let x = dx > 0 ? width / 2 : Float(size.width) - width + 25
        let page = try XCTUnwrap(Desktop.main.lead())
        loom_host_open_window(0, "Swipe", Float(size.width), Float(size.height), false, false, page)
        var next = 0
        _ = try captureData(size, wait: 0.5, step: { _ in
            switch next {
            case 0: loom_host_send_swipe(150, 35, dx)
            case 3: for kind: UInt32 in 0...2 { loom_host_send_mouse(kind, x, 35, false, 1) }
            case 6: return false
            default: break
            }
            next += 1
            return true
        })
        XCTAssertEqual(emitted, ["swipe \(action)"])
    }

    func testReadAfterLiftingInAHostedList() throws { try swipeInWindow(80, action: "read") }
    func testPinAfterLiftingInAHostedList() throws { try swipeInWindow(-115, action: "pin") }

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
        screen.frame(size, scale: 1, time: 1)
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
}
