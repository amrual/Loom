@testable import LoomDesktop
@testable import LoomRenderer
import CLoomHost
import LoomCompiler
import LoomCore
import XCTest

final class RowPinsTests: XCTestCase {
    private static let size = CGSize(width: 200, height: 300)
    private static let rows = """
    state rows = range(40)
    ScrollView { List(spacing: 0) { for row in rows key row { Rect().id("row-\\(row)").frame(height: 50).fillWidth() }.rowHeight(50) } }.fillWidth().fillHeight()
    """
    private static let fits = """
    state rows = range(40)
    ViewThatFits {
        HStack(spacing: 0) { Rect().frame(width: 500, height: 10); ScrollView { Rect().frame(height: 900) } }
        ScrollView { List(spacing: 0) { for row in rows key row { Rect().frame(height: 50).fillWidth() }.rowHeight(50) } }.fillWidth().fillHeight()
    }
    """
    private static let log = """
    state log = []
    on rowPinRows(first, last) { log = log + ["rows \\(first) \\(last)"] }
    on rowPinHeld(id, held, away) { log = log + ["\\(id) \\(held) \\(away)"] }
    on rowPinScroll(moving) { log = log + ["scroll \\(moving)"] }

    """
    private static let days = log + """
    ZStack(alignment: .topLeading) {
        for day in range(4) key day {
            Rect().frame(height: 20).fillWidth().onTap { emit("day", day) }.rowPin(id: "d\\(day)", from: day * 10, to: day * 10 + 9, line: 8).id("d\\(day)")
        }
    }.fillWidth().fillHeight()
    """
    private static let topics = log + """
    ZStack(alignment: .topLeading) {
        for topic in [0, 3, 14, 26] key topic {
            Rect().frame(height: 24).fillWidth().rowPin(id: "t\\(topic)", from: topic, until: topic == 0 ? 3 : topic == 3 ? 14 : topic == 14 ? 26 : nil, line: 8, level: 1).id("t\\(topic)")
        }
        for day in range(4) key day { Rect().frame(height: 20).fillWidth().rowPin(id: "d\\(day)", from: day * 10, until: day < 3 ? day * 10 + 10 : nil, line: 8).id("d\\(day)") }
    }.fillWidth().fillHeight()
    """
    private static let changing = log + """
    state split = false
    ZStack(alignment: .topLeading) {
        Rect().frame(height: 20).fillWidth().rowPin(id: "date", from: 4, to: 15, line: 8).id("date")
        Rect().frame(height: 20).fillWidth().rowPin(id: "next", from: 16, until: nil, line: 8).id("next")
        Rect().frame(width: 30, height: 30).rowPin(id: "whole", from: split ? 9 : 6, to: 10, line: 10, edge: .bottom).id("whole")
        if split { Rect().frame(width: 30, height: 30).rowPin(id: "part", from: 6, to: 7, line: 10, edge: .bottom).id("part") }
        if split { Rect().frame(width: 30, height: 30).rowPin(id: "late", from: 100, line: 10, edge: .bottom).id("late") }
    }.fillWidth().fillHeight()
    """

    private final class Pair {
        let page: Screen, list: Screen, pins: Screen, scale: Double
        private(set) var time = 0.0

        init(_ pins: String, over list: String = rows, scale: Double = 1, rightToLeft: Bool = false, pinsFirst: Bool = false) throws {
            func open(_ source: String) throws -> Screen {
                let screen = try Screen(document: LoomCompiler.compile(source), title: "", size: size, state: [:], rightToLeft: rightToLeft)
                screen.clock.uptime = { 0 }
                return screen
            }
            let names = pinsFirst ? ["pins", "list"] : ["list", "pins"]
            page = try open("ZStack(alignment: .topLeading) { \(names.map { "Media(\"\($0)\").fillWidth().fillHeight()" }.joined(separator: "\n")) }.fillWidth().fillHeight()")
            (self.list, self.pins, self.scale) = try (open(list), open(pins), scale)
            let (list, pins) = (self.list, self.pins)
            page.embedded = { $0 == "list" ? list : pins }
            pins.pinRows(to: list)
            frame(after: 0)
        }

        func frame(after seconds: Double = 0.001) {
            time += seconds
            page.frame(size, scale: scale, time: time)
        }

        var scroll: Element { list.runtime.lazyForEaches[0].verticalListPlace!.scroll }

        func scroll(to offset: CGFloat) {
            list.wakeForReading()
            scroll.settleScroll(at: offset)
            frame()
        }

        func set(rows: [Int]) { list.runtime.set("rows", .list(rows.map { .int($0) })) }

        func pin(_ id: String) -> Element? { pins.element(withId: id) }

        func tops(_ ids: [String]) -> [CGFloat] {
            ids.map { pin($0).map { pins.window($0).bounds(CGRect(origin: .zero, size: $0.frame.size)).minY } ?? .nan }
        }

        func paths(_ ids: [String], over duration: Double) -> [[CGFloat]] {
            let start = time
            var result = ids.map { _ in [CGFloat]() }
            for fraction in [0, 0.25, 0.5, 0.75, 1] {
                if fraction > 0 { frame(after: start + duration * fraction - time) }
                for (index, id) in ids.enumerated() {
                    guard pin(id) != nil, let shown = pins.hostedPage?.presentation(id) else { continue }
                    result[index].append(CGFloat(shown.y))
                }
            }
            return result
        }

        func path(_ id: String, over duration: Double) -> [CGFloat] { paths([id], over: duration)[0] }

        func log() -> [String] {
            defer { pins.runtime.set("log", .list([])) }
            return pins.runtime.value(of: "log")?.asList?.compactMap(\.asString) ?? []
        }
    }

    private func check(_ found: [CGFloat], _ expected: [CGFloat], _ message: String = "", line: UInt = #line) {
        XCTAssertEqual(found.count, expected.count, message, line: line)
        for (a, b) in zip(found, expected) where !(abs(a - b) < 0.006) { XCTFail("\(message): \(found) is not \(expected)", line: line) }
    }

    func testTheDocumentMayChangeTheRowsWhileItHearsWhatFloats() throws {
        let pair = try Pair("""
        on rowPinHeld(id, held) { emit("held", id, held) }
        ZStack(alignment: .topLeading) {
            for day in range(4) key day { Rect().frame(height: 20).fillWidth().rowPin(id: "d\\(day)", from: day * 10, to: day * 10 + 9, line: 8).id("d\\(day)") }
        }.fillWidth().fillHeight()
        """)
        var heard: [[Value]] = []
        pair.pins.emitted = { [unowned pair] _, arguments in
            heard.append(arguments)
            pair.set(rows: Array(0 ..< 40 + heard.count))
            pair.list.relayout()
            pair.pins.hostedPage?.follow()
            return true
        }
        pair.scroll(to: 700)
        XCTAssertEqual(heard, [[.string("d0"), .bool(false)], [.string("d1"), .bool(true)]])
        heard = []
        check(pair.tops(["d1"]), [8])
        pair.scroll(to: 1200)
        XCTAssertEqual(heard, [[.string("d1"), .bool(false)], [.string("d2"), .bool(true)]])
    }

    func testThePinsAreDrawnWhereTheyStand() throws {
        let pins = "Rect().fill(\"#c00000\").frame(height: 20).fillWidth()"
        let pair = try Pair("ZStack(alignment: .topLeading) { \(pins).rowPin(from: 0, to: 9, line: 8); \(pins).rowPin(from: 10, to: 19, line: 8); \(pins).rowPin(from: 99) }.fillWidth().fillHeight()")
        let twin = try Screen(document: LoomCompiler.compile("ZStack(alignment: .topLeading) { \(Self.rows.split(separator: "\n")[1]); \(pins).offset(y: 8); \(pins).offset(y: 70) }.fillWidth().fillHeight()"
            .replacingOccurrences(of: "in rows", with: "in range(40)")), title: "", size: Self.size, state: [:])
        let options = ["--size", "200x300", "--scale", "2"]
        pair.list.wakeForReading()
        pair.scroll.settleScroll(at: 430)
        XCTAssertEqual(try pictureData(pair.page, options), try pictureData(twin, options))
    }

    func testRowsReplacedOrSwappedOneForOneAreFoundByTheirKeys() throws {
        let pair = try Pair("ZStack(alignment: .topLeading) { for row in [3, 4, 100] key row { Rect().frame(height: 20).fillWidth().rowPin(from: row).id(\"p\\(row)\") } }.fillWidth().fillHeight()")
        check(pair.tops(["p3", "p4"]), [150, 200])
        pair.set(rows: Array(0..<39) + [100])
        pair.frame()
        check(pair.tops(["p100"]), [1950])
        pair.set(rows: [0, 1, 2, 4, 3] + Array(5..<39) + [100])
        pair.frame()
        check(pair.tops(["p3", "p4"]), [200, 150])
        var keyCalls = 0, hostSalt = 0
        let libraries = LoomLibraries([LoomLibrary(name: "probe", summary: "Count", functions: [LoomFunction("key", ["x"], kind: .pure, access: .public, summary: "Key")])])
        libraries.implement("probe.key") { args in
            keyCalls += 1
            return args.first?.asInt.map { Value.int($0 + hostSalt) } ?? .null
        }
        let doc = try LoomCompiler.compile("""
        import probe
        state rows = range(40)
        state salt = 0
        ScrollView { List(spacing: 0) { for row in rows key probe.key(row + salt) { Rect().frame(height: 50).fillWidth() }.rowHeight(50) } }.fillWidth().fillHeight()
        """, libraries: libraries)
        let screen = try Screen(document: doc, title: "", size: Self.size, state: [:], libraries: libraries), runtime = screen.runtime
        let pins = try Screen(document: LoomCompiler.compile("""
        ZStack(alignment: .topLeading) {
            for id in [3, 4, 13, 14] key id { Rect().fillWidth().frame(height: 50).rowPin(from: id).id("p\\(id)") }
            Rect().fillWidth().frame(height: 20).rowPin(from: 13).id("short")
        }.fillWidth().fillHeight()
        """), title: "", size: Self.size, state: [:])
        pins.pinRows(to: screen)
        var now = 0.0
        func place() { now += 0.01; screen.frame(Self.size, scale: 1, time: now) }
        func read() -> Int {
            let before = keyCalls
            pins.frame(Self.size, scale: 1, time: now)
            return keyCalls - before
        }
        place()
        screen.wakeForReading()
        let scroll = try XCTUnwrap(runtime.root.firstScrollDescendant)
        func top(_ id: String) throws -> CGFloat {
            let e = try XCTUnwrap(pins.element(withId: id))
            return pins.window(e).apply(.zero).y + screen.shownOffset(of: scroll).y
        }
        XCTAssertEqual(read(), 40)
        runtime.set("rows", .list(([0, 1, 2, 4, 3] + Array(5..<40)).map(Value.int)))
        place()
        XCTAssertEqual(read(), 40)
        XCTAssertEqual(try [top("p3"), top("p4")], [200, 150])
        var scrollCalls = 0
        for offset in stride(from: 0, through: 1700, by: 20) {
            scroll.settleScroll(at: CGFloat(offset))
            place()
            XCTAssertEqual(screen.shownOffset(of: scroll).y, CGFloat(offset))
            scrollCalls += read()
        }
        XCTAssertEqual(scrollCalls, 0)
        runtime.set("salt", .int(10))
        place()
        XCTAssertEqual(read(), 40)
        XCTAssertEqual(try [top("p13"), top("p14"), top("short")], [200, 150, 230])
        hostSalt = -10
        runtime.refreshEnvironment()
        place()
        XCTAssertEqual(read(), 40)
        XCTAssertEqual(try [top("p3"), top("p4")], [200, 150])
    }

    func testAPinnedPageAtRestDoesNotRequestAFrame() throws {
        let pair = try Pair(Self.days)
        let scroll = pair.scroll
        scroll.settleScroll(at: 700)
        pair.frame()
        XCTAssertEqual(pair.list.shownOffset(of: scroll).y, 700)
        pair.pins.holdRowPins()
        scroll.settleScroll(at: 735)
        pair.frame()
        pair.pins.releaseRowPins(duration: 0.2)
        pair.frame()
        pair.frame(after: 0.25)
        pair.frame()
        XCTAssertEqual(pair.list.shownOffset(of: scroll).y, 735)
        let page = try XCTUnwrap(pair.pins.hostedPage)
        for _ in 0..<3 {
            check(pair.tops(["d1"]), [8])
            XCTAssertFalse(page.isMoving)
            XCTAssertNil(page.nextWake)
            XCTAssertNil(pair.pins.clock.next)
            XCTAssertNil(pair.pins.painter.wake)
            XCTAssertNil(pair.page.painter.wake)
            XCTAssertEqual(pair.list.hostedPage?.isAwake, false)
            pair.frame()
        }
        scroll.settleScroll(at: 0)
        pair.frame()
        XCTAssertEqual(pair.list.shownOffset(of: scroll).y, 0)
        check(pair.tops(["d0"]), [8])
    }

    func testTheWindowWaitsForTheLastScrollOfAnEmbeddedList() throws {
        let pair = try Pair(Self.days)
        pair.scroll(to: 10)
        pair.frame(after: 0.15)
        pair.scroll(to: 20)
        XCTAssertEqual(pair.log().filter { $0.hasPrefix("scroll") }, ["scroll true"])
        pair.frame(after: 0.19)
        XCTAssertEqual(loom_host_page_pace(), 0.014, accuracy: 0.001)
        XCTAssertNil(pair.pins.hostedPage?.nextWake)
        XCTAssertEqual(pair.log(), [])
        pair.frame(after: 0.011)
        XCTAssertEqual(pair.log(), ["scroll false"])
        pair.frame()
        XCTAssertTrue(loom_host_page_pace().isInfinite)
        XCTAssertNil(pair.pins.hostedPage?.nextWake(includingParts: true))
        XCTAssertNil(pair.page.painter.wake)
    }

    func testChangingTheSourceWhileHoldingDoesNotFreezeTheNextList() throws {
        for detach in [false, true] {
            let pair = try Pair(Self.days), other = try Pair(Self.days)
            pair.pins.holdRowPins()
            pair.scroll(to: 150)
            check(pair.tops(["d1"]), [500])
            if detach {
                pair.pins.pinRows(to: nil)
                pair.frame()
            }
            pair.pins.pinRows(to: other.list)
            pair.frame()
            other.scroll(to: 160)
            pair.frame()
            check(pair.tops(["d1"]), [340])
            other.scroll(to: 190)
            pair.frame()
            check(pair.tops(["d1"]), [310])
        }
    }

    func testTheOverlayRestsIfTheSourceHasNotDrawnOrIsDirtyOffscreen() throws {
        let pair = try Pair(Self.days)
        let other = try Screen(document: LoomCompiler.compile(Self.rows), title: "", size: Self.size, state: [:])
        other.clock.uptime = { 0 }
        pair.pins.pinRows(to: other)
        func rests() throws {
            for _ in 0..<3 {
                pair.frame()
                XCTAssertFalse(pair.page.pinsLag)
                XCTAssertNil(pair.page.painter.wake)
                XCTAssertNil(pair.pins.hostedPage?.nextWake(includingParts: true))
                XCTAssertFalse(try XCTUnwrap(pair.pins.hostedPage).isMoving)
            }
        }
        try rests()
        other.frame(Self.size, scale: 1, time: pair.time)
        pair.frame()
        check(pair.tops(["d1"]), [500])
        other.wakeForReading()
        let scroll = try XCTUnwrap(other.runtime.root.firstScrollDescendant)
        scroll.settleScroll(at: 150)
        other.frame(Self.size, scale: 1, time: pair.time)
        pair.frame()
        check(pair.tops(["d1"]), [350])
        XCTAssertNotNil(pair.pins.hostedPage?.nextWake(includingParts: true))
        other.runtime.set("rows", .list((0..<50).map(Value.int)))
        try rests()
        other.frame(Self.size, scale: 1, time: pair.time)
        pair.frame()
        check(pair.tops(["d1"]), [350])
        try rests()
    }

    func testAnOverlayDrawnFirstKeepsItsHoldAndScrollNoticeAcrossAPrepend() throws {
        let pair = try Pair(Self.days, pinsFirst: true)
        pair.frame()
        pair.scroll(to: 150)
        pair.frame()
        check(pair.tops(["d1"]), [350])
        XCTAssertEqual(pair.log().filter { $0.hasPrefix("scroll") }, ["scroll true"])
        pair.pins.holdRowPins()
        pair.set(rows: Array(-2..<40))
        pair.frame()
        check(pair.tops(["d1"]), [350])
        pair.frame()
        XCTAssertEqual(pair.log().filter { $0.hasPrefix("scroll") }, [])
        pair.scroll(to: 300)
        pair.frame()
        check(pair.tops(["d1"]), [350])
        pair.pins.releaseRowPins(duration: 0.2, timing: .named("linear"))
        pair.frame()
        func position() throws -> CGFloat {
            let pin = try XCTUnwrap(pair.pin("d1"))
            let shown = try XCTUnwrap(pair.pins.hostedPage?.presentation(pin.style.id))
            return shown.frame.minY + CGFloat(shown.y) - pin.frame.minY
        }
        check(pair.tops(["d1"]), [300])
        check(try [position()], [350])
        pair.frame(after: 0.15)
        check(try [position()], [312.5])
        XCTAssertEqual(pair.log().filter { $0.hasPrefix("scroll") }, [])
        pair.frame(after: 0.06)
        check(try [position()], [300])
        check(pair.tops(["d1"]), [300])
        XCTAssertEqual(pair.log().filter { $0.hasPrefix("scroll") }, ["scroll false"])
        pair.frame()
        XCTAssertNil(pair.page.painter.wake)
    }

    func testAPinOverlayDrawnFirstRestsWhileTheListKeepsAppending() throws {
        let pair = try Pair(Self.days, pinsFirst: true)
        pair.frame()
        pair.scroll(to: 150)
        pair.frame()
        check(pair.tops(["d1"]), [350])
        XCTAssertEqual(pair.log().filter { $0.hasPrefix("scroll") }, ["scroll true"])
        for i in 0..<5 {
            var rows = Array(0..<(41 + i))
            rows.swapAt(10, 11)
            pair.set(rows: rows)
            pair.frame(after: 0.1)
            check(pair.tops(["d1"]), [i == 0 ? 350 : 400])
        }
        XCTAssertEqual(pair.log().filter { $0.hasPrefix("scroll") }, ["scroll false"])
        pair.frame()
        XCTAssertNil(pair.page.painter.wake)
    }

    func testAnEarlyReleaseUsesTheNextListLayout() throws {
        let pair = try Pair(Self.days, pinsFirst: true)
        pair.frame()
        pair.pins.holdRowPins()
        var rows = Array(0..<40)
        rows.swapAt(10, 11)
        pair.set(rows: rows)
        pair.pins.releaseRowPins(duration: 0.2, timing: .named("linear"))
        pair.frame()
        check(pair.tops(["d1"]), [500])
        pair.frame(after: 0.1)
        let pin = try XCTUnwrap(pair.pin("d1"))
        let shown = try XCTUnwrap(pair.pins.hostedPage?.presentation(pin.style.id))
        check([shown.frame.minY + CGFloat(shown.y) - pin.frame.minY], [525])
        pair.frame(after: 0.11)
        check(pair.tops(["d1"]), [550])
        XCTAssertNil(pair.page.painter.wake)
    }

    func testADirectScrollFollowsTheListInTheChosenAlternative() throws {
        let strip = """
        ZStack(alignment: .topLeading) {
            ScrollView(.horizontal) { Rect().frame(width: 500, height: 50) }.frame(width: 200, height: 50)
            ScrollView { List(spacing: 0) { for row in range(40) key row { Rect().frame(height: 50).fillWidth() }.rowHeight(50) } }.fillWidth().fillHeight()
        }.fillWidth().fillHeight()
        """
        let header = """
        ZStack(alignment: .topLeading) {
            ScrollView { VStack(spacing: 0) {
                Rect().frame(height: 500).fillWidth()
                List(spacing: 0) { for row in range(40) key row { Rect().frame(height: 50).fillWidth() }.rowHeight(50) }
            } }.fillWidth().fillHeight()
            ScrollView { List(spacing: 0) { for row in range(20) key row { Rect().frame(height: 30).fillWidth() }.rowHeight(30) } }.frame(width: 50, height: 100)
        }.fillWidth().fillHeight()
        """
        for (source, offset, top) in [(Self.fits, 160, 340), (strip, 160, 340), (header, 600, 400)] as [(String, CGFloat, CGFloat)] {
            let pair = try Pair(Self.days, over: source)
            pair.list.wakeForReading()
            let scroll = try XCTUnwrap(pair.list.runtime.root.firstScrollDescendant)
            pair.frame()
            scroll.settleScroll(at: offset)
            pair.frame()
            XCTAssertEqual(pair.list.shownOffset(of: scroll).y, offset)
            check(pair.tops(["d1"]), [top])
        }
    }

    func testTheDocumentHearsWhenTheListScrollsAndRests() throws {
        let pair = try Pair(Self.days)
        XCTAssertEqual(pair.log(), ["rows 0 11", "d0 true false"])
        pair.scroll(to: 14)
        XCTAssertEqual(pair.log(), ["d0 true true", "scroll true"])
        pair.frame(after: 0.15)
        pair.scroll(to: 505)
        XCTAssertEqual(pair.log(), ["rows 4 22", "d0 false false", "d1 true true"])
        pair.frame(after: 0.19)
        XCTAssertEqual(pair.log(), [])
        XCTAssertEqual(try XCTUnwrap(pair.pins.hostedPage?.nextWake(includingParts: true)), 0.01, accuracy: 0.001)
        XCTAssertNil(pair.pins.hostedPage?.nextWake)
        pair.frame(after: 0.02)
        XCTAssertEqual(pair.log(), ["scroll false"])
        pair.frame()
        pair.set(rows: Array(-2..<40))
        pair.frame()
        XCTAssertEqual(pair.list.shownOffset(of: pair.scroll).y, 605)
        pair.set(rows: Array(-2..<60))
        pair.frame()
        pair.set(rows: Array(-4..<58))
        pair.frame()
        XCTAssertEqual(pair.list.shownOffset(of: pair.scroll).y, 705)
        XCTAssertFalse(pair.log().contains { $0.hasPrefix("scroll") })
        pair.set(rows: Array(-6..<56))
        pair.scroll(to: 745)
        XCTAssertEqual(pair.list.shownOffset(of: pair.scroll).y, 845)
        XCTAssertEqual(pair.log().last, "scroll true")
        pair.scroll(to: pair.scroll.maxScrollOffset)
        pair.frame(after: 0.21)
        for (rows, end) in [(Array(-6..<50), 2500), ([], 0), (Array(0..<40), 0)] as [([Int], CGFloat)] {
            _ = pair.log()
            pair.set(rows: rows)
            pair.frame()
            XCTAssertEqual(pair.list.shownOffset(of: pair.scroll).y, end)
            XCTAssertFalse(pair.log().contains { $0.hasPrefix("scroll") }, "\(end)")
        }
        pair.frame()
        for screen in [pair.page, pair.list, pair.pins] { XCTAssertNil(screen.painter.wake ?? screen.clock.next) }
    }

    func testAnAnimatedJumpNamesEveryPinOnItsWayAtOnce() throws {
        let list = "import scroll\non jump(y) { scroll.toOffset(\"feed\", y, true) }\n" + Self.rows + ".id(\"feed\")"
        let pair = try Pair(Self.days, over: list)
        _ = pair.log()
        XCTAssertTrue(pair.list.runtime.handle("jump", [.double(1200)]))
        pair.frame()
        XCTAssertLessThan(pair.list.shownOffset(of: pair.scroll).y, 1000)
        XCTAssertEqual(pair.log(), ["rows 18 35", "d0 false false", "d1 true true", "d2 true true", "scroll true"])
        for _ in 0..<40 {
            pair.frame(after: 1.0 / 60)
            check(pair.tops(["d1"]), [min(8, (980 - pair.list.shownOffset(of: pair.scroll).y).rounded())])
        }
        XCTAssertEqual(pair.list.shownOffset(of: pair.scroll).y, 1200)
        XCTAssertEqual(pair.log(), ["d1 false false", "scroll false"])
    }

    func testAfterAHeldChangeThePinsTravelWithTheirRows() throws {
        let pair = try Pair(Self.changing)
        func change(from offset: CGFloat, by way: CGFloat? = nil, _ rows: [Int], to end: CGFloat? = nil, split: Bool = false) {
            pair.set(rows: Array(0..<40))
            pair.pins.runtime.set("split", .bool(false))
            pair.frame()
            pair.scroll(to: offset)
            pair.frame(after: 1)
            let before = pair.tops(["date", "next", "whole"])
            pair.pins.holdRowPins()
            if let way {
                pair.scroll(to: way)
                pair.pins.holdRowPins()
            }
            pair.set(rows: rows)
            if split { pair.pins.runtime.set("split", .bool(true)) }
            pair.frame()
            if let end { pair.scroll(to: end) }
            check(pair.tops(["date", "next", "whole"]), before)
            pair.pins.releaseRowPins(duration: 0.2)
            pair.frame()
        }
        change(from: 100, Array(-2..<40))
        check(pair.tops(["date", "next", "whole"]), [100, 700, 260])
        for path in pair.paths(["date", "next", "whole"], over: 0.2) { check(path, [0, 0, 0, 0, 0]) }
        change(from: 700, (0..<40).filter { $0 < 12 || $0 > 13 })
        let nextAndWhole = pair.paths(["next", "whole"], over: 0.2)
        check(nextAndWhole[0], [0, 0, 0, 0, 0])
        check(nextAndWhole[1], [-100, -62.19, -31.54, -9.35, 0])
        change(from: 0, (0..<40).filter { $0 != 8 } + [100], to: 30, split: true)
        check(pair.tops(["date", "next", "whole", "part", "late"]), [170, 720, 370, 270, 1920])
        let partAndLate = pair.paths(["part", "late"], over: 0.2)
        check(partAndLate[0], [30, 18.66, 9.46, 2.80, 0])
        check(partAndLate[1], [0, 0, 0, 0, 0])
        change(from: 100, (0..<40).filter { $0 != 8 } + [100], to: 130, split: true)
        check(pair.tops(["date", "next", "whole", "part", "late"]), [70, 620, 270, 240, 1820])
        let wholeAndPart = pair.paths(["whole", "part"], over: 0.2)
        check(wholeAndPart[0], [-10, -10, -10, -6.54, 0])
        check(wholeAndPart[1], [20, 18.66, 9.46, 2.80, 0])
        change(from: 150, by: 200, Array(0..<40), to: 250, split: true)
        check(pair.tops(["part"]), [120])
        check(pair.path("part", over: 0.2), [100, 62.19, 31.54, 9.35, 0])
        change(from: 150, Array(0..<40), to: 260)
        XCTAssertEqual(pair.pins.hostedPage?.nextWake, 0)
        let dateAndNext = pair.paths(["date", "next"], over: 0.2)
        check(dateAndNext[0], [42, 0.40, 0, 0, 0])
        check(dateAndNext[1], [110, 68.40, 34.69, 10.28, 0])
        XCTAssertFalse(try XCTUnwrap(pair.pins.hostedPage).isMoving)
        pair.frame(after: 0.2)
        XCTAssertNil(pair.pins.painter.wake)
        hold(LoomStandardLibrary.reduceMotionOverride, true) { LoomStandardLibrary.reduceMotionOverride = $0 }
        change(from: 150, Array(0..<40), to: 260)
        check(pair.path("next", over: 0.2), [0, 0, 0, 0, 0])
        XCTAssertNil(pair.pins.painter.wake)
    }

    func testASecondHoldBeforeTheNextFrameKeepsTheFirstPlaces() throws {
        let pair = try Pair(Self.changing)
        pair.scroll(to: 700)
        pair.frame(after: 1)
        let before = pair.tops(["next", "whole"])
        pair.pins.holdRowPins()
        pair.pins.releaseRowPins(duration: 0.2)
        pair.pins.holdRowPins()
        pair.set(rows: (0..<40).filter { $0 < 12 || $0 > 13 })
        pair.frame()
        check(pair.tops(["next", "whole"]), before)
        pair.pins.releaseRowPins(duration: 0.2)
        pair.frame()
        check(pair.path("whole", over: 0.2), [-100, -62.19, -31.54, -9.35, 0])
    }

    func testAPinMovesInStepWithTheAnimatedRowItBelongsTo() throws {
        let pair = try Pair(Self.changing)
        pair.scroll(to: 640)
        pair.frame(after: 1)
        pair.pins.holdRowPins()
        pair.list.change(0.2) { $0.set("rows", .list((0..<40).filter { $0 != 15 }.map { .int($0) })) }
        pair.pins.releaseRowPins(duration: 0.2)
        pair.frame()
        let rows = pair.list.runtime.lazyForEaches[0].children, next = try XCTUnwrap(pair.pin("next"))
        let row = try XCTUnwrap(rows.first { pair.list.runtime.rowKey(of: $0) == .int(16) }?.children.first)
        var seen: Set<Int> = []
        for _ in 0..<12 {
            let pose = try XCTUnwrap(pair.pins.hostedPage?.presentation(next.style.id))
            let shown = pose.frame.minY + CGFloat(pose.y) - next.frame.minY
            let place = try XCTUnwrap(pair.list.hostedPage?.presentation(row.style.id)).frame.minY - pair.list.shownOffset(of: pair.scroll).y
            XCTAssertEqual(shown, place, accuracy: 0.51)
            seen.insert(Int(shown))
            pair.frame(after: 0.02)
        }
        XCTAssertGreaterThan(seen.count, 5)
    }

    func testAPinSlidesFromOneLeaderToTheNext() throws {
        let pair = try Pair(Self.topics)
        pair.scroll(to: 440)
        check(pair.tops(["t3"]), [28])
        check(pair.path("t3", over: 0.35), [0, 0, 0, 0, 0])
        pair.scroll(to: 460)
        check(pair.tops(["t3"]), [60])
        XCTAssertEqual(pair.pins.hostedPage?.nextWake, 0)
        check(pair.path("t3", over: 0.35), [-32, -16.92, -7.00, -1.37, 0])
        XCTAssertFalse(try XCTUnwrap(pair.pins.hostedPage).isMoving)
        pair.frame(after: 0.36)
        XCTAssertNil(pair.pins.painter.wake)
        for (offset, top) in [(470, 50), (475, 45)] as [(CGFloat, CGFloat)] {
            pair.scroll(to: offset)
            check(pair.tops(["t3"]), [top])
            check(pair.path("t3", over: 0.35), [0, 0, 0, 0, 0])
        }
        hold(LoomStandardLibrary.reduceMotionOverride, true) { LoomStandardLibrary.reduceMotionOverride = $0 }
        pair.scroll(to: 440)
        check(pair.tops(["t3"]), [28])
        check(pair.path("t3", over: 0.35), [0, 0, 0, 0, 0])
        XCTAssertNil(pair.pins.painter.wake)
    }

    func testAPinTakesClicksWhereItStands() throws {
        let pair = try Pair(Self.days)
        func hit(_ y: CGFloat) -> String? { pair.pins.hit(CGPoint(x: 50, y: y)) { $0.kind == .rect }?.element.style.id }
        pair.scroll(to: 700)
        XCTAssertEqual(hit(15), "d1")
        XCTAssertNil(hit(2))
        XCTAssertNil(hit(60))
        pair.pins.pinRows(to: nil)
        pair.frame()
        check(pair.tops(["d1"]), [0])
        XCTAssertEqual(hit(5), "d3")
        pair.pins.pinRows(to: pair.list)
        XCTAssertNil(hit(5))
        pair.frame()
        XCTAssertEqual(hit(15), "d1")
        let other = try Screen(document: LoomCompiler.compile(Self.rows), title: "", size: Self.size, state: ["rows": .list((20..<60).map { .int($0) })])
        other.frame(Self.size, scale: 1, time: 0)
        pair.pins.pinRows(to: other)
        pair.frame()
        check(pair.tops(["d2", "d3"]), [8, 500])
        XCTAssertLessThan(try XCTUnwrap(pair.tops(["d1"]).first), -1000)
    }

    func testAPinTakesClicksFarOutsideItsParent() throws {
        let pair = try Pair("VStack(spacing: 0) { ZStack { Rect().frame(height: 20).fillWidth().onTap { }.rowPin(id: \"day\", from: 10, to: 19).id(\"day\") }.frame(height: 20); HStack { Rect().frame(height: 20).fillWidth() }.id(\"rest\") }")
        pair.scroll(to: 300)
        check(pair.tops(["day"]), [200])
        XCTAssertEqual(pair.pins.hit(CGPoint(x: 50, y: 210), Screen.interactive)?.element.style.id, "day")
    }

    func testWheelOverAMediaInsideAPinUsesItsHitPoint() throws {
        let pair = try Pair("""
        ZStack(alignment: .topLeading) {
            ZStack { Media("nested").fillWidth().fillHeight() }.frame(height: 30).fillWidth().rowPin(from: 10, until: nil, line: 8)
        }.fillWidth().fillHeight()
        """)
        let child = try Screen(document: LoomCompiler.compile("Rect().fillWidth().fillHeight()"), title: "", size: Self.size, state: [:])
        var points: [CGPoint] = []
        child.hostTakesWheel = { point, _ in points.append(point); return true }
        pair.pins.embedded = { $0 == "nested" ? child : nil }
        for (offset, y) in [(300, 210), (500, 18), (350, 160)] {
            pair.scroll(to: CGFloat(offset))
            let point = CGPoint(x: 50, y: y)
            XCTAssertTrue(pair.pins.scroll(point, dx: 0, dy: -10, precise: true))
            XCTAssertEqual(child.local(point), CGPoint(x: 50, y: 10))
        }
        XCTAssertEqual(points, Array(repeating: CGPoint(x: 50, y: 10), count: 3))
    }

    func testAPinnedMediaKeepsItsNestedWheelTargetAcrossFrames() throws {
        let pair = try Pair("""
        ZStack(alignment: .topLeading) {
            ScrollView { Rect().frame(height: 900).fillWidth() }.fillWidth().fillHeight()
            ZStack {
                Media("nested").fillWidth().fillHeight()
                Media("button").fillWidth().fillHeight()
            }.frame(height: 30).fillWidth().rowPin(from: 10, until: nil, line: 8)
        }.fillWidth().fillHeight()
        """)
        let child = try Screen(document: LoomCompiler.compile(#"Media("inner").fillWidth().fillHeight()"#), title: "", size: Self.size, state: [:])
        let inner = try Screen(document: LoomCompiler.compile(Self.rows), title: "", size: Self.size, state: [:])
        let button = try Screen(document: LoomCompiler.compile("Rect().fillWidth().fillHeight().onTap { }"), title: "", size: Self.size, state: [:])
        button.passesThroughNonInteractive = true
        pair.pins.embedded = { $0 == "nested" ? child : button }
        child.embedded = { $0 == "inner" ? inner : nil }
        var points: [CGPoint] = [], above: [CGPoint] = [], probes = 0
        button.hostTakesWheel = { point, _ in above.append(point); return false }
        child.isReached = { _ in probes += 1; return true }
        inner.hostTakesWheel = { point, _ in points.append(point); return false }
        pair.scroll(to: 300)
        pair.page.scrollingByTouch = true
        let point = CGPoint(x: 50, y: 210)
        XCTAssertTrue(pair.pins.scroll(point, dx: 0, dy: -10, precise: true))
        XCTAssertTrue(pair.pins.wheelPath.taker === child)
        XCTAssertTrue(pair.pins.wheelPath.screens.first === button)
        XCTAssertTrue(child.wheelPath.taker === inner)
        XCTAssertGreaterThan(probes, 0)
        probes = 0
        pair.pins.wakeForReading()
        let back = try XCTUnwrap(pair.pins.runtime.root.firstScrollDescendant)
        back.settleScroll(at: 10)
        pair.scroll(to: 310)
        XCTAssertEqual(pair.pins.shownOffset(of: back).y, 10)
        XCTAssertTrue(pair.pins.scroll(point, dx: 0, dy: -10, precise: true))
        XCTAssertEqual(probes, 0)
        XCTAssertEqual(points, [CGPoint(x: 50, y: 10), CGPoint(x: 50, y: 20)])
        XCTAssertEqual(above, points)
        pair.frame()
        XCTAssertEqual(inner.shownOffset(of: try XCTUnwrap(inner.runtime.lazyForEaches.first?.verticalListPlace?.scroll)).y, 20)
        pair.page.scrollingByTouch = false
        _ = pair.pins.scroll(CGPoint(x: 50, y: 245), dx: 0, dy: -10, precise: true)
        XCTAssertTrue(pair.pins.wheelPath.taker === child)
        XCTAssertEqual(points.last, CGPoint(x: 50, y: 55))
        XCTAssertEqual(above, points)
    }

    func testTheListUnderThePinsScrollsAndTakesClicks() throws {
        let pair = try Pair(Self.days, over: Self.rows.replacingOccurrences(of: ".fillWidth() }.rowHeight", with: ".fillWidth().onTap { emit(\"row\", row) } }.rowHeight"))
        pair.pins.passesThroughNonInteractive = true
        var events: [String] = []
        for screen in [pair.list, pair.pins] {
            screen.hear { name, arguments in events.append("\(name) \(arguments[0].text)") }
        }
        func click(_ y: CGFloat) {
            pair.page.down(CGPoint(x: 50, y: y), button: 0, clicks: 1, modifiers: 0)
            pair.page.up(CGPoint(x: 50, y: y), button: 0, clicks: 1, modifiers: 0)
        }
        XCTAssertTrue(pair.page.scroll(CGPoint(x: 50, y: 100), dx: 0, dy: -700, precise: true))
        pair.frame()
        XCTAssertEqual(pair.list.shownOffset(of: pair.scroll).y, 700)
        for y in [4, 15, 40] as [CGFloat] { click(y) }
        XCTAssertEqual(events, ["row 14", "day 1", "row 14"])
    }

    func testAPinThatMovesUnderTheRestingPointerIsHovered() throws {
        func hovers(_ name: String) -> String { ".onHover { emit(\"\(name)\", hovering) }" }
        let pair = try Pair(Self.days.replacingOccurrences(of: ".onTap { emit(\"day\", day) }", with: ".onTap { }" + hovers("day")),
                            over: Self.rows.replacingOccurrences(of: ".fillWidth() }.rowHeight", with: ".fillWidth()\(hovers("row")) }.rowHeight"))
        pair.pins.passesThroughNonInteractive = true
        var hovered: [String] = []
        for screen in [pair.list, pair.pins] {
            screen.hear { name, arguments in hovered = arguments[0].isTruthy ? hovered + [name] : hovered.filter { $0 != name } }
        }
        pair.scroll(to: 440)
        pair.page.move(CGPoint(x: 50, y: 40), held: false)
        XCTAssertEqual(hovered, ["row"])
        for (way, name) in [(-25, "day"), (-20, "row")] {
            XCTAssertTrue(pair.page.scroll(CGPoint(x: 50, y: 40), dx: 0, dy: Double(way), precise: true))
            pair.frame()
            XCTAssertEqual(hovered, [name])
        }
        XCTAssertEqual(pair.list.shownOffset(of: pair.scroll).y, 485)
        pair.frame()
        XCTAssertEqual(pair.pins.painter.rowPins?.moved, false)
    }

    func testPinsUnderTheListGetOneMoreFrameAfterItMoved() throws {
        let pair = try Pair(Self.days, over: "state tall = 3\n" + Self.rows.replacingOccurrences(of: "50", with: "row == tall ? 90 : 50"), pinsFirst: true)
        func settles(_ line: UInt = #line) {
            XCTAssertEqual(pair.page.painter.wake, 0, line: line)
            pair.frame()
            XCTAssertNil(pair.page.painter.wake, line: line)
        }
        settles()
        check(pair.tops(["d0", "d1"]), [8, 540])
        for (tall, top) in [(12, 500), (15, 500), (39, 500), (-1, 500)] {
            pair.list.runtime.set("tall", .int(tall))
            pair.frame()
            settles()
            check(pair.tops(["d1"]), [CGFloat(top)])
        }
        for (rows, top) in [(Array(0..<39) + [100], 500), ([0, 10] + Array(2..<10) + [1] + Array(11..<39) + [100], 50), (Array(2..<40), 400)] {
            pair.set(rows: rows)
            pair.frame()
            settles()
            check(pair.tops(["d1"]), [CGFloat(top)])
        }
        XCTAssertNil(try Pair(Self.days).page.painter.wake)
    }
}
