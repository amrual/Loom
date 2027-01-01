import CLoomHost
@testable import LoomRenderer
@testable import LoomCore

final class TokenTests: DesktopTextTestCase {
    override var size: CGSize { CGSize(width: 300, height: 200) }

    private func openTokens(_ field: String, people: Int = 3, named: Bool = true, query: String = "", rightToLeft: Bool = false,
                            focused: Bool = false, below: String = "", state: String = "") throws -> Screen {
        let screen = try open("""
        state people = \(list(people, named: named))
        state query = "\(query)"
        \(state)
        on add(id) { people = people + [["id": id, "title": "Added"]] }
        on drop(id) { people = filter(people, p => p.id != id) }
        on replace(id, text) { people = people + [["id": id, "title": "Added"]]; query = text }
        on read() { emit("query", query) }
        VStack(spacing: 0, alignment: .leading) {
            \(field)
                .onRemove { emit("remove", id == nil ? "nil" : id); people = filter(people, p => p.id != id) }
                .onChange { emit("change", newValue) }
            \(below)
            Spacer()
        }
        """, rightToLeft: rightToLeft)
        if focused { screen.focus(on: "t") }
        return screen
    }

    private func list(_ people: Int, named: Bool = true) -> String {
        "[" + (0..<people).map { "[\"id\": \($0 + 1), \"title\": \"\(named ? "P\($0 + 1)" : "")\"]" }.joined(separator: ", ") + "]"
    }

    private static let plain = "TokenField(\"Find\", text: $query, tokens: people).id(\"t\")"

    private func click(_ screen: Screen, _ down: CGPoint, releasedAt up: CGPoint? = nil, selects: [String]? = nil, line: UInt = #line) {
        screen.click(down, to: up ?? down)
        screen.frame(size, scale: 1, time: 0)
        if let selects { XCTAssertEqual(selected(screen), selects, line: line) }
    }

    private func press(_ screen: Screen, _ keys: String..., modifiers: UInt32 = 0, selects: [String]? = nil, line: UInt = #line) {
        for key in keys {
            screen.key(key, modifiers: modifiers)
            screen.frame(size, scale: 1, time: 0)
        }
        if let selects { XCTAssertEqual(selected(screen), selects, line: line) }
    }

    private func send(_ screen: Screen, _ name: String, _ arguments: [Value] = []) {
        screen.send(name, arguments)
        screen.frame(size, scale: 1, time: 0)
    }

    private func type(_ screen: Screen, _ text: String) {
        screen.type(text)
        screen.frame(size, scale: 1, time: 0)
    }

    private func tokens(_ screen: Screen) -> [Access.Node] { screen.accessNodes().filter { $0.role == .button } }
    private func selected(_ screen: Screen) -> [String] { tokens(screen).filter { $0.selected == true }.map(\.label) }
    private func field(_ screen: Screen) throws -> Access.Node { try XCTUnwrap(screen.accessNodes().first { $0.role == .field }) }

    private func query(_ screen: Screen) -> String? {
        events = []
        screen.send("read")
        return events.last
    }

    private func frame(_ screen: Screen, _ index: Int) -> CGRect { tokens(screen).dropFirst(index).first?.frame ?? .zero }

    private func point(_ screen: Screen, _ index: Int, clear: Bool = false) -> CGPoint {
        let frame = frame(screen, index)
        return CGPoint(x: clear ? frame.maxX - 14.5 : frame.minX + 4, y: frame.midY)
    }

    private func chips(_ screen: Screen, at time: Double? = nil, in bounds: CGSize? = nil, scale: Double = 1) throws -> [LoomPresentedChip] {
        if let time { screen.frame(bounds ?? size, scale: scale, time: time) }
        let handle = try XCTUnwrap(screen.hostedPage?.handle)
        var items: [LoomPresentedChip] = []
        while case let chip = loom_host_page_chip(handle, UInt32(items.count)), chip.part != 0 { items.append(chip) }
        XCTAssertFalse(items.isEmpty)
        return items
    }

    private func hitToken(_ screen: Screen, _ point: CGPoint) throws -> UInt64? {
        var known: [ObjectIdentifier: [Value]] = [:]
        let way = try XCTUnwrap(screen.runtime.pagePath(to: try element(screen, "t"), &known))
        var hit = try XCTUnwrap(screen.hostedPage?.observe([.string("tokenAt"), .list(way), .double(point.x), .double(point.y)]))
        return hit.byte() == nil ? nil : try XCTUnwrap(hit.integer(8))
    }
    func testTokenMotionWakesOnlyWhileMovingAndShakesTheFailedPart() throws {
        hold(LoomStandardLibrary.reduceMotionOverride, false) { LoomStandardLibrary.reduceMotionOverride = $0 }
        let screen = try openTokens(#"TokenField("Find", text: $query, tokens: people, failed: query == "bad" ? [2] : []).id("t")"#)
        func wake(_ time: Double? = nil) throws -> Double { try XCTUnwrap(chips(screen, at: time).first).wake }
        XCTAssertEqual(try wake(), .infinity)
        send(screen, "drop", [.int(1)])
        XCTAssertEqual(tokens(screen).map(\.label), ["P2", "P3"])
        XCTAssertEqual(try wake(), 1.0 / 60)
        XCTAssertEqual(try wake(1), .infinity)
        screen.show(["query": .string("bad")])
        let failed = try chips(screen, at: 2)
        XCTAssertEqual(failed.map(\.id), [2, 3])
        for token in failed { XCTAssertEqual(token.shake.isNaN ? nil : token.shake, token.id == 2 ? -3 : nil) }
        XCTAssertEqual(try wake(3), .infinity)
        let retired = point(screen, 1)
        screen.send("drop", [.int(3)])
        XCTAssertEqual(try wake(4), 1.0 / 60)
        XCTAssertNil(try hitToken(screen, retired))
        XCTAssertEqual(try wake(4.21), .infinity)
    }

    func testTokenMotionRetargetsAcrossRows() throws {
        hold(LoomStandardLibrary.reduceMotionOverride, false) { LoomStandardLibrary.reduceMotionOverride = $0 }
        for reduced in [false, true] {
            LoomStandardLibrary.reduceMotionOverride = reduced
            let screen = try openTokens(Self.plain, people: 8, named: false), before = tokens(screen)
            func chip(_ id: Int64, at time: Double? = nil) throws -> LoomPresentedChip { try XCTUnwrap(chips(screen, at: time, scale: 2).first { $0.id == id }) }
            screen.send("drop", [.int(1)])
            send(screen, "add", [.int(9)])
            XCTAssertEqual(try chips(screen).filter(\.leaving).map(\.id), [1])
            XCTAssertEqual(try chip(9).scale, reduced ? 1 : 0.6)
            XCTAssertEqual(try chip(9).opacity, 0)
            XCTAssertEqual(try hitToken(screen, CGPoint(x: 10, y: 10)), 2)
            screen.wear(try Palette(file: nil, name: "Night"))
            XCTAssertEqual(try chip(1, at: 0.07).scale < 1, !reduced)
            XCTAssertEqual(try chip(1).opacity, 1 - (try chip(9).opacity), accuracy: 0.001)
            let point = try chip(8)
            XCTAssertTrue(point.y > frame(screen, 6).minY && point.y < before[7].frame.minY)
            screen.send("drop", [.int(2)])
            XCTAssertEqual(try [chip(8, at: 0.07).x, chip(8).y], [point.x, point.y])
            XCTAssertEqual(try chips(screen, at: reduced ? 0.28 : 0.6, scale: 2).first?.wake, .infinity)
        }
    }

    func testTokensFollowTheWidthOfTheFieldWithoutMotion() throws {
        let screen = try openTokens(Self.plain, people: 8, named: false), narrow = CGSize(width: 180, height: 200)
        let wide = tokens(screen).map(\.frame)
        XCTAssertEqual(try chips(screen, at: 1, in: narrow).last?.wake, .infinity)
        XCTAssertNotEqual(tokens(screen).map(\.frame), wide)
        screen.send("drop", [.int(1)])
        XCTAssertEqual(try chips(screen, at: 1, in: narrow).first { $0.id == 8 }?.moving, true)
        XCTAssertEqual(try chips(screen, at: 1.07).first { $0.id == 8 }?.moving, false)
        XCTAssertEqual(try chips(screen).filter(\.leaving).map(\.id), [1])
    }

    func testTokenMotionEndsWithItsWindow() throws {
        let other = try openTokens(Self.plain)
        weak var fading: RustHostedPage?
        do {
            let screen = try openTokens(Self.plain, people: 40, named: false)
            send(screen, "drop", [.int(1)])
            fading = screen.hostedPage
            XCTAssertEqual(try chips(screen).filter(\.leaving).map(\.id), [1])
            XCTAssertEqual(try chips(other, at: 0.05).first?.wake, .infinity)
        }
        XCTAssertNil(fading)
    }

    func testTheFieldGrowsWithItsRowsUpToFour() throws {
        func height(_ people: Int) throws -> CGFloat {
            let screen = try openTokens(Self.plain, people: people, named: false, below: #"TextField("Below")"#)
            return try XCTUnwrap(screen.accessNodes().first { $0.label == "Below" }).frame.minY
        }
        XCTAssertEqual(try [0, 7, 8, 40].map(height), [30, 56, 56, 108])
        let screen = try openTokens(Self.plain, people: 8, named: false)
        XCTAssertEqual(tokens(screen).map(\.frame.minX), [5, 44, 83, 122, 161, 200, 239, 5])
        XCTAssertEqual(tokens(screen).map(\.frame.minY), [4, 4, 4, 4, 4, 4, 4, 30])
    }

    func testLongTitlesAreShortenedToTheField() throws {
        let titles = ["A", "A longer title", String(repeating: "A long title ", count: 20)].map { "\"\($0)\"" }.joined(separator: ", ")
        let screen = try openTokens("TokenField(\"Find\", text: $query, tokens: [\(titles)])")
        let frames = tokens(screen).map(\.frame), widths = frames.map(\.width)
        XCTAssertEqual(widths, widths.sorted())
        XCTAssertEqual(Set(widths).count, 3)
        XCTAssertEqual(frames.map(\.height), [22, 22, 22])
        XCTAssertEqual(frames.last?.minY, 30)
        XCTAssertGreaterThan(widths.last ?? 0, 200)
        XCTAssertLessThanOrEqual(frames.last?.maxX ?? .infinity, 295)
    }

    func testPaddingWiderThanTheFieldKeepsItsLayout() throws {
        let screen = try openTokens(Self.plain + ".padding(20).frame(width: 20)"), field = try element(screen, "t")
        XCTAssertLessThan(field.frame.width, field.style.padding.horizontal)
        XCTAssertEqual((1...3).map { screen.tokenRect(field, token: $0)?.minY }, [24, 50, 76])
    }

    func testTheTextMovesBackWhenARemovedTokenMakesRoom() throws {
        let screen = try openTokens(Self.plain, query: String(repeating: "m", count: 12), focused: true)
        press(screen, "end")
        let id = try XCTUnwrap(screen.typedField).session
        XCTAssertEqual(screen.caret(id, 0..<0)?.width, 0)
        click(screen, point(screen, 0, clear: true))
        XCTAssertGreaterThan(try XCTUnwrap(screen.caret(id, 0..<0)).width, 0)
    }

    func testTokensMirrorInARightToLeftWindow() throws {
        let screen = try openTokens(Self.plain, rightToLeft: true)
        let first = frame(screen, 0)
        XCTAssertEqual(first.maxX, 295, accuracy: 0.01)
        XCTAssertEqual(frame(screen, 1).maxX, first.minX - 5, accuracy: 0.01)
        click(screen, CGPoint(x: first.minX + 14.5, y: first.midY))
        XCTAssertEqual(events, ["remove 1"])
        click(screen, CGPoint(x: frame(screen, 0).maxX - 4, y: first.midY), selects: ["P2"])
        press(screen, "left", selects: ["P3"])
        press(screen, "right", "right", selects: ["P2"])
    }

    func testTheCaretFollowsTheTokens() throws {
        func caret(_ screen: Screen) throws -> CGRect {
            screen.focus(on: "t")
            return try XCTUnwrap(screen.caret(XCTUnwrap(screen.typedField).session, 0..<0))
        }
        for people in [3, 8] {
            let screen = try openTokens(Self.plain, people: people), line = screen.type.line("Hg", Face(family: Palette.system, size: 13, weight: 400), Ink(0, 0, 0))
            let drop = line.baselines[0] - (line.ascent - line.descent) / 2 - Double(line.size.height) / 2, caret = try caret(screen), last = frame(screen, people - 1)
            XCTAssertEqual(caret.minX, last.maxX + 10, accuracy: 0.01)
            XCTAssertEqual(caret.midY, last.midY + drop, accuracy: 0.01)
        }
        let screen = try openTokens(Self.plain, rightToLeft: true)
        XCTAssertEqual(try caret(screen).maxX, frame(screen, 2).minX - 10, accuracy: 0.01)
    }

    func testAPressedTokenLeavesAnotherFieldFocusedUntilItIsReleased() throws {
        let screen = try openTokens(Self.plain, below: #"TextField("Other").id("other")"#)
        func focused() -> [String] { screen.accessNodes().filter(\.focused).map(\.label) }
        screen.focus(on: "other")
        click(screen, point(screen, 0, clear: true))
        XCTAssertEqual(tokens(screen).map(\.label), ["P2", "P3"])
        XCTAssertEqual(focused(), ["Other"])
        click(screen, point(screen, 0), releasedAt: CGPoint(x: 150, y: 150))
        XCTAssertEqual(focused(), ["Other"])
        click(screen, point(screen, 0), selects: ["P2"])
        XCTAssertEqual(focused(), ["Find"])
    }

    func testReturningToTheTextDeselectsTheToken() throws {
        let screen = try openTokens(Self.plain)
        click(screen, point(screen, 0), selects: ["P1"])
        let text = try field(screen)
        click(screen, CGPoint(x: text.frame.midX, y: text.frame.midY), selects: [])
        click(screen, point(screen, 0), selects: ["P1"])
        screen.perform(text, .focus, value: .nan, text: "")
        XCTAssertEqual(selected(screen), [])
        press(screen, "backspace", selects: ["P3"])
        XCTAssertEqual(events, [])
    }

    func testCommandsOfAnEmptyTextDeselectTheToken() throws {
        let commands: [(Screen, UInt32) throws -> Void] = [
            { screen, _ in screen.key("a", modifiers: 16) },
            { screen, _ in screen.key("end", modifiers: 16) },
            { screen, _ in screen.key("home", modifiers: 0) },
            { screen, _ in try screen.perform(self.field(screen), .edit, value: .nan, text: "") },
        ]
        for (index, command) in commands.enumerated() {
            let screen = try openTokens(Self.plain, focused: true)
            let session = try XCTUnwrap(screen.typedField).session
            click(screen, point(screen, 1), selects: ["P2"])
            try command(screen, session)
            XCTAssertEqual(selected(screen), [], "\(index)")
        }
    }

    func testPastingOnlyLineBreaksKeepsTheSelectedToken() throws {
        let screen = try openTokens(Self.plain, focused: true)
        click(screen, point(screen, 1), selects: ["P2"])
        let session = try XCTUnwrap(screen.typedField).session
        for text in ["\n", "\r\n"] {
            screen.paste(text)
            screen.edit(4, session: session, range: nil, text: text, selected: nil)
            screen.frame(size, scale: 1, time: 0)
            XCTAssertEqual(selected(screen), ["P2"])
            XCTAssertEqual(screen.typedField?.text, "")
        }
        screen.paste("a\r\nb")
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(selected(screen), [])
        XCTAssertEqual(screen.typedField?.text, "a b")
    }

    func testAFieldThatPassesTheFocusOnKeepsTheOtherCaret() throws {
        let screen = try openTokens(Self.plain + #".onFocus { emit("focus") }"#, people: 2,
                                    below: #"TextField("Other", text: $other).id("other")"#, state: #"state other = "abc""#)
        var moved = false
        screen.emitted = { [weak screen] _, _ in
            guard !moved else { return true }
            moved = true
            return screen?.focus(on: "other") == true
        }
        click(screen, point(screen, 0))
        XCTAssertTrue(moved)
        type(screen, "d")
        XCTAssertEqual(screen.runtime.value(of: "other"), .string("abcd"))
    }

    func testBackspaceSelectsTheLastTokenBeforeRemovingIt() throws {
        let screen = try openTokens(Self.plain, focused: true)
        type(screen, "a")
        press(screen, "backspace", selects: [])
        XCTAssertEqual(events, ["change a", "change "])
        press(screen, "backspace", selects: ["P3"])
        type(screen, "b")
        XCTAssertEqual(selected(screen), [])
        press(screen, "backspace", "backspace", "backspace")
        XCTAssertEqual(events, ["change a", "change ", "change b", "change ", "remove 3"])
    }

    func testSelectedTextIsDeletedBeforeAToken() throws {
        let screen = try openTokens(Self.plain, query: "abc", focused: true)
        press(screen, "home", "left", selects: ["P3"])
        press(screen, "a", modifiers: 16, selects: [])
        press(screen, "backspace")
        XCTAssertEqual(events, ["change "])
        XCTAssertEqual(tokens(screen).count, 3)
    }

    func testArrowsFollowTheQueryWhenItRunsOppositeToTheWindow() throws {
        for (mirrored, text, arrow, edited) in [(true, "ab", "right", "a-b"), (false, "אב", "left", "א-ב")] {
            let screen = try openTokens(Self.plain, query: text, rightToLeft: mirrored, focused: true)
            press(screen, "home", arrow, selects: [])
            type(screen, "-")
            XCTAssertEqual(query(screen), "query \(edited)")
            press(screen, "home", arrow, "backspace")
            XCTAssertEqual(events.last, "change -\(text.dropFirst())")
            XCTAssertEqual(tokens(screen).count, 3)
            press(screen, "home", "backspace", arrow, selects: ["P2"])
        }
    }

    func testArrowsKeepTheirDirectionThroughARightToLeftField() throws {
        let typed = try openTokens(Self.plain, query: "ab", rightToLeft: true, focused: true)
        press(typed, "home", "left", selects: [])
        press(typed, "backspace", "right", selects: ["P2"])
        press(typed, "left", selects: ["P3"])
        press(typed, "left", selects: [])
        let empty = try openTokens(Self.plain, rightToLeft: true, focused: true)
        press(empty, "right", "right", selects: ["P2"])
    }

    private func embedded(takesFocus: Bool) throws -> (Screen, Screen) {
        let window = try open("VStack(spacing: 0) { TextField(\"Outer\").id(\"outer\"); Media(\"screen:child\").frame(width: 300, height: 100)\(takesFocus ? "" : ".takesFocus(false)") }")
        let child = try openTokens(Self.plain)
        window.embedded = { $0 == "screen:child" ? child : nil }
        window.frame(size, scale: 1, time: 0)
        XCTAssertTrue(window.focus(on: "outer"))
        return (window, child)
    }

    func testAScreenThatDeclinesFocusSelectsNoToken() throws {
        let (window, child) = try embedded(takesFocus: false)
        click(window, point(window, 1), selects: [])
        XCTAssertFalse(child.editing)
        XCTAssertEqual(window.accessNodes().filter(\.focused).map(\.label), ["Outer"])
    }

    func testQueriesRewrittenWhileTyping() throws {
        for (first, names) in [("ann,bo", ["ann", "eve"]), ("a", ["A"]), ("ann,", ["ann"])] {
            let screen = try open("""
            state people = []
            state query = ""
            on read() { emit("query", query) }
            VStack {
                \(Self.plain).onChange {
                    if newValue == "ann,bo" {
                        people = people + [["id": 1, "title": "ann"]]
                        query = "bo"
                    } else if newValue == "eve," {
                        people = people + [["id": 2, "title": "eve"]]
                    } else if newValue == "a" { query = "A" }
                    else if newValue == "A," { people = [["id": 1, "title": "A"]] }
                    else if newValue == "ann," { people = [["id": 1, "title": "ann"]] }
                }
                TextField("Other")
            }
            """)
            screen.focus(on: "t")
            screen.type(first)
            switch first {
            case "ann,":
                press(screen, "tab")
                XCTAssertEqual(screen.accessNodes().filter(\.focused).map(\.label), ["Other"])
            case "a": type(screen, ",")
            default:
                screen.frame(size, scale: 1, time: 0)
                XCTAssertEqual(tokens(screen).map(\.label), ["ann"])
                XCTAssertEqual(query(screen), "query bo")
                press(screen, "a", modifiers: 16)
                type(screen, "eve,")
            }
            XCTAssertEqual(tokens(screen).map(\.label), names, first)
            XCTAssertEqual(query(screen), "query ", first)
        }
    }

    func testAnAddedTokenScrollsTheFieldTowardsItsEnd() throws {
        let screen = try openTokens(Self.plain, people: 40, named: false)
        XCTAssertEqual(frame(screen, 14).minY, 56)
        send(screen, "add", [.int(41)])
        XCTAssertEqual(frame(screen, 0), .zero)
        XCTAssertEqual(frame(screen, 14).minY, 4)
        screen.focus(on: "t")
        screen.scroll(CGPoint(x: 100, y: 50), dx: 0, dy: 300, precise: false)
        send(screen, "add", [.int(42)])
        XCTAssertEqual(try field(screen).frame.maxY, 104)
    }

    func testTokensWithTheSameIdAreSelectedOneByOne() throws {
        let screen = try open("""
        state people = [["id": 1, "title": "Ann"], ["title": "Bo"]]
        state query = ""
        on rename() { people = [["id": 1, "title": "Eve"], ["title": "Bo"]] }
        TokenField("Find", text: $query, tokens: people).id("t").onRemove { emit("remove", id) }
        """)
        screen.focus(on: "t")
        press(screen, "left", selects: ["Bo"])
        press(screen, "left", selects: ["Ann"])
        press(screen, "right")
        send(screen, "rename")
        XCTAssertEqual(selected(screen), ["Bo"])
        press(screen, "right", selects: [])
        XCTAssertEqual(events, [])
    }

    func testOverflowingFieldsScrollUnlessBusy() throws {
        for (modifier, scrolls) in [("", true), (".busy(true)", false)] {
            let screen = try openTokens(Self.plain + modifier, people: 40)
            let before = tokens(screen).map(\.frame)
            XCTAssertEqual(before.last, .zero)
            XCTAssertEqual(screen.scrolls(at: CGPoint(x: 100, y: 50)), scrolls)
            screen.scroll(CGPoint(x: 100, y: 50), dx: 0, dy: -30, precise: false)
            screen.frame(size, scale: 1, time: 0)
            guard scrolls else {
                XCTAssertEqual(tokens(screen).map(\.frame), before)
                continue
            }
            let index = try XCTUnwrap(tokens(screen).firstIndex { $0.frame != .zero })
            XCTAssertGreaterThan(index, 0)
            click(screen, point(screen, index), selects: ["P\(index + 1)"])
            for _ in index..<39 { press(screen, "right") }
            XCTAssertEqual(selected(screen), ["P40"])
            XCTAssertEqual(frame(screen, 39).maxY, 104)
            type(screen, "a")
            XCTAssertEqual(tokens(screen).first?.frame, .zero)
            XCTAssertEqual(try field(screen).frame.maxY, 104)
        }
    }

    private func overflowing(_ source: String) throws -> Screen {
        try open("state people = \(list(40, named: false))\nstate query = \"\"\n\(source)")
    }

    func testAnOverflowingFieldScrollsBeforeTheRowAroundIt() throws {
        let screen = try row(beside: "TextField(\"Beside\").frame(width: 300)")
        let first = try XCTUnwrap(tokens(screen).first).frame, over = CGPoint(x: first.midX, y: first.midY)
        for _ in 0..<5 {
            screen.scroll(over, dx: 0, dy: -60, precise: false)
            screen.frame(size, scale: 1, time: 0)
        }
        let last = try XCTUnwrap(tokens(screen).last).frame
        XCTAssertEqual(tokens(screen).first?.frame, .zero)
        XCTAssertEqual(last.minX - first.minX, 156)
        XCTAssertEqual(last.minY - first.minY, 78)
    }

    private static let nestedField = "ScrollView { VStack(spacing: 0) { \(plain)\nRect().frame(width: 300, height: 600) } }"

    private func row(beside view: String) throws -> Screen {
        try overflowing("ScrollView(axis: .horizontal) { \(Self.plain).frame(width: 300)\n\(view) }.id(\"row\")")
    }

    func testTheBarOfAnOverflowingFieldCanBeDragged() throws {
        let screen = try openTokens(Self.plain, people: 40, named: false), element = try element(screen, "t")
        XCTAssertTrue(screen.focus(on: "t"))
        let knob = CGPoint(x: element.frame.width - 5, y: try XCTUnwrap(screen.knob(of: element)).midY)
        screen.down(CGPoint(x: knob.x, y: knob.y), button: 0, clicks: 1, modifiers: 0)
        XCTAssertTrue(screen.bar.shown === element)
        screen.move(CGPoint(x: knob.x, y: 190), held: true)
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(element.scrollOffset.y, 52, accuracy: 0.01)
        screen.up(CGPoint(x: knob.x, y: 190), button: 0, clicks: 1, modifiers: 0)
        screen.frame(size, scale: 1, time: 0)
        XCTAssertNil(screen.bar.shown)
        XCTAssertTrue(screen.editing)
        XCTAssertEqual(selected(screen), [])
        XCTAssertEqual(events, [])
    }

    func testADisabledFieldHasNoBar() throws {
        let screen = try openTokens(Self.plain + ".disabled(true)", people: 40, named: false), element = try element(screen, "t")
        XCTAssertGreaterThan(element.maxScrollOffset, 0)
        screen.move(CGPoint(x: 295, y: 50), held: false)
        XCTAssertNil(screen.bar.shown)
    }

    func testAnOverflowingFieldGlidesToItsEndAndKeepsTheViewAroundIt() throws {
        let screen = try overflowing("""
        on liveScroll(phase, y, id, t) { emit("live", phase) }
        \(Self.nestedField).id("outer")
        """)
        let outer = try element(screen, "outer"), over = CGPoint(x: 100, y: 50), start = frame(screen, 14).minY
        XCTAssertTrue(screen.scroll(over, dx: 0, dy: -10, precise: true))
        XCTAssertEqual(start - frame(screen, 14).minY, 10)
        XCTAssertTrue(screen.glide(over, dx: 0, dy: -20))
        XCTAssertEqual(start - frame(screen, 14).minY, 30)
        XCTAssertFalse(screen.glide(over, dx: 0, dy: -40))
        XCTAssertEqual(start - frame(screen, 14).minY, 52)
        XCTAssertFalse(screen.glide(over, dx: 0, dy: -40))
        XCTAssertTrue(screen.scroll(over, dx: 0, dy: -40, precise: true))
        XCTAssertEqual(outer.scrollOffset.y, 0)
        XCTAssertEqual(events, [])
    }

    func testATrackpadGestureStaysWithTheViewItBeganOver() throws {
        let screen = try overflowing("""
        VStack(spacing: 0) {
            TokenField("Find", text: $query, tokens: people).id("t")
            Rect().frame(width: 300, height: 90).onScroll { emit("wheel", phase) }
        }
        """)
        let element = try element(screen, "t"), tokens = CGPoint(x: 100, y: 50), view = CGPoint(x: 100, y: 150)
        func scroll(_ points: CGPoint...) { for p in points { screen.scroll(p, dx: 0, dy: -10, precise: true) } }
        scroll(tokens, view, tokens)
        _ = screen.lift()
        XCTAssertEqual(events, [])
        XCTAssertEqual(element.scrollOffset.y, 20)
        scroll(view, tokens)
        _ = screen.lift()
        XCTAssertEqual(events, ["wheel began", "wheel changed", "wheel ended"])
        XCTAssertEqual(element.scrollOffset.y, 20)
    }

    func testScreenReadersFindTheTextInItsRow() throws {
        XCTAssertEqual(try field(openTokens(Self.plain, people: 8, named: false)).frame, CGRect(x: 49, y: 30, width: 246, height: 22))
        let screen = try openTokens(Self.plain, people: 40)
        for action in [Access.Action.reveal, .focus] {
            screen.scroll(CGPoint(x: 100, y: 50), dx: 0, dy: 300, precise: false)
            screen.frame(size, scale: 1, time: 0)
            XCTAssertEqual(try field(screen).frame, .zero)
            screen.perform(try field(screen), action, value: .nan, text: "")
            screen.frame(size, scale: 1, time: 0)
            XCTAssertEqual(try field(screen).frame.maxY, 104)
        }
    }

    func testScreenReadersReachTokensBeforeTheText() throws {
        let screen = try openTokens(Self.plain, query: "abc")
        let nodes = screen.accessNodes()
        XCTAssertEqual(nodes.map(\.label), ["P1", "P2", "P3", "Find"])
        XCTAssertEqual(nodes.map(\.role), [.button, .button, .button, .field])
        XCTAssertEqual(Set(nodes.map(\.part)).count, 4)
        let first = try XCTUnwrap(nodes.first), second = try XCTUnwrap(nodes.dropFirst().first), third = try XCTUnwrap(nodes.dropFirst(2).first)
        screen.perform(second, .press, value: .nan, text: "")
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(selected(screen), ["P2"])
        press(screen, "backspace", "right")
        XCTAssertEqual(events, ["remove 2"])
        XCTAssertEqual(tokens(screen).map(\.part), [first.part, third.part])
        screen.perform(second, .press, value: .nan, text: "")
        XCTAssertEqual(selected(screen), [])
        screen.perform(third, .press, value: .nan, text: "")
        XCTAssertEqual(selected(screen), ["P3"])
    }

    func testScreenReadersRevealTokensOutsideTheVisibleRows() throws {
        let screen = try openTokens(Self.plain, people: 40)
        let last = try XCTUnwrap(tokens(screen).last)
        XCTAssertEqual(last.frame, .zero)
        screen.perform(last, .reveal, value: .nan, text: "")
        screen.frame(size, scale: 1, time: 0)
        XCTAssertEqual(tokens(screen).last?.frame.maxY, 104)
    }

    func testScreenReadersDoNotScrollToARemovedToken() throws {
        let screen = try openTokens(Self.plain, people: 40, named: false), field = try element(screen, "t"), removed = tokens(screen)[1]
        XCTAssertEqual(tokens(screen)[28].frame, .zero)
        click(screen, point(screen, 1, clear: true))
        XCTAssertEqual(events, ["remove 2"])
        screen.perform(removed, .reveal, value: .nan, text: "")
        XCTAssertEqual(field.scrollOffset.y, 0)
    }

    func testAPressedTokenOfAnEmbeddedScreenTakesTheKeyboard() throws {
        let (window, _) = try embedded(takesFocus: true)
        let token = try XCTUnwrap(tokens(window).first)
        window.described[Screen.Described(id: token.id, part: token.part)] = token
        window.perform(token.id, part: token.part, action: Access.Action.press.rawValue, value: .nan, text: "")
        press(window, "backspace")
        XCTAssertEqual(events, ["remove 1"])
    }

    func testUnusualTokensStayWithinTheField() throws {
        let screen = try openTokens("TokenField(\"Find\", text: $query, tokens: [\"One\", [\"name\": \"Two\\nlines\"], [\"id\": \"x\", \"title\": 5], 7]).frame(width: 20)")
        XCTAssertEqual(tokens(screen).map(\.label), ["One", "Two lines", "5", "7"])
        XCTAssertTrue(tokens(screen).allSatisfy { $0.frame.maxX <= 20 })
        click(screen, CGPoint(x: frame(screen, 0).minX + 1, y: frame(screen, 0).midY))
        press(screen, "backspace")
        XCTAssertEqual(events, ["remove 0"])
    }
}
